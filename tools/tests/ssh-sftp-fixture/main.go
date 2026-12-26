// yshell real SSH+SFTP TEST FIXTURE ONLY (test / CI infrastructure).
//
// A small local SSH server speaking real SSH (golang.org/x/crypto/ssh) with a
// real SFTP v3 subsystem backed by github.com/pkg/sftp's RequestServer and a
// rooted OS directory. It is NOT an OS PTY, NOT a product backend, and must
// never be shipped or presented as a real shell. It lives in the repo under
// tools/tests/ssh-sftp-fixture, is built into target/fixture/bin by
// `cargo xtask fixture`, and is never part of the product or `cargo xtask dist`.
// Runtime data (root, keys copies, logs, config) stays under
// target/fixture/runtime and is gitignored.
//
// - password auth (default gpui-test / hunter2) AND public-key auth (configured
//   authorized key file(s));
// - session "shell"/PTY: deterministic fixture shell (prompt, echo, hello,
//   rows/cols, exit, unknown command);
// - session "subsystem" "sftp": real pkg/sftp v3 server rooted at -root, with
//   POSIX paths where "/" is the fixture root (list/open/read/write/stat/
//   lstat/mkdir/rename/remove/rmdir/setstat[chmod,truncate,times]/realpath);
// - JSON-lines operation log at -log (logs/server.log);
// - built-in self-test client (-selftest) used by `cargo xtask fixture --selftest`.
package main

import (
	"bytes"
	"crypto/subtle"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"log"
	"net"
	"os"
	"os/signal"
	"path"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"syscall"
	"time"
	"unicode/utf8"

	"github.com/pkg/sftp"
	"golang.org/x/crypto/ssh"
)

const prompt = "gpui-test@中文终端:~$ "

const banner = "yshell GPUI E2E SSH+SFTP fixture shell (simplified interactive shell, not a real OS PTY)\r\n" +
	"commands: hello | rows | cols | help | exit\r\n"

// ---------------------------------------------------------------------------
// JSON-lines operation log.
// ---------------------------------------------------------------------------

type logEvent struct {
	Time   string `json:"time"`
	Event  string `json:"event"`
	Session string `json:"session,omitempty"`
	User   string `json:"user,omitempty"`
	Client string `json:"client,omitempty"`
	Path   string `json:"path,omitempty"`
	Target string `json:"target,omitempty"`
	Detail string `json:"detail,omitempty"`
	Error  string `json:"error,omitempty"`
	Names  []string `json:"names,omitempty"`
	Mode   string `json:"mode,omitempty"`
	Bytes  int64  `json:"bytes,omitempty"`
	Cols   int    `json:"cols,omitempty"`
	Rows   int    `json:"rows,omitempty"`
	Pid    int    `json:"pid,omitempty"`
	Port   int    `json:"port,omitempty"`
}

type eventLogger struct {
	mu sync.Mutex
	f  *os.File
}

func newEventLogger(filePath string) (*eventLogger, error) {
	if err := os.MkdirAll(filepath.Dir(filePath), 0o755); err != nil {
		return nil, err
	}
	f, err := os.OpenFile(filePath, os.O_CREATE|os.O_APPEND|os.O_WRONLY, 0o644)
	if err != nil {
		return nil, err
	}
	return &eventLogger{f: f}, nil
}

func (l *eventLogger) event(ev logEvent) {
	if l == nil {
		return
	}
	ev.Time = time.Now().UTC().Format(time.RFC3339Nano)
	body, err := json.Marshal(ev)
	if err != nil {
		return
	}
	body = append(body, '\n')
	l.mu.Lock()
	_, _ = l.f.Write(body)
	_ = l.f.Sync()
	l.mu.Unlock()
}

// ---------------------------------------------------------------------------
// Deterministic fixture shell (same semantics as the earlier GPUI e2e fixture).
// ---------------------------------------------------------------------------

type terminal struct {
	mu     sync.Mutex
	ch     ssh.Channel
	state  *eventLogger
	sess   string
	cols   int
	rows   int
	line   []byte
	lastCR bool
	esc    int
	closed bool
	onExit func()
}

func (t *terminal) emitLocked(s string) {
	if t.closed {
		return
	}
	_, _ = io.WriteString(t.ch, s)
}

func (t *terminal) promptLocked() { t.emitLocked(prompt) }

func (t *terminal) start() {
	t.mu.Lock()
	defer t.mu.Unlock()
	t.emitLocked(banner)
	t.promptLocked()
}

func (t *terminal) resize(cols, rows int) {
	if cols <= 0 || rows <= 0 {
		return
	}
	t.mu.Lock()
	defer t.mu.Unlock()
	t.cols, t.rows = cols, rows
	if t.closed {
		return
	}
	t.emitLocked(fmt.Sprintf("\r\n[resize] cols=%d rows=%d\r\n", cols, rows))
	t.promptLocked()
}

func (t *terminal) handleLineLocked(line string) (exit bool) {
	trimmed := strings.TrimSpace(line)
	t.emitLocked("\r\n")
	if trimmed == "" {
		t.promptLocked()
		return false
	}
	t.state.event(logEvent{Event: "shell_command", Session: t.sess, Detail: trimmed, Cols: t.cols, Rows: t.rows})
	switch trimmed {
	case "hello":
		t.emitLocked("hello from yshell GPUI e2e SSH fixture\r\n")
	case "rows", "cols", "size":
		t.emitLocked(fmt.Sprintf("rows=%d cols=%d\r\n", t.rows, t.cols))
	case "osc8":
		// Stage F test-only command: a real OSC 8 hyperlink whose visible
		// label is not a URL, followed by a plain-text URL, so the Shell's
		// OSC 8 + plain-text link detection can be exercised end to end.
		t.emitLocked("\x1b]8;;https://example.test/osc8\x1b\\OSC8LINK\x1b]8;;\x1b\\ and http://plain.test/url done\r\n")
	case "wrap":
		// Stage F test-only command: one logical line that soft-wraps over at
		// least two rows at the current terminal width (triple-click merge).
		t.emitLocked("WRAPSTART-" + strings.Repeat("X", t.cols+8) + "-WRAPEND\r\n")
	case "help":
		t.emitLocked("commands: hello | rows | cols | help | exit\r\n")
	case "exit", "quit":
		t.emitLocked("bye from yshell GPUI e2e SSH fixture\r\n")
		t.closed = true
		return true
	default:
		t.emitLocked(fmt.Sprintf("unknown command: %s\r\n", trimmed))
	}
	t.promptLocked()
	return false
}

func (t *terminal) handleData(data []byte) {
	t.mu.Lock()
	closeNow := false
	for _, b := range data {
		if closeNow || t.closed {
			break
		}
		switch t.esc {
		case 1:
			if b == '[' || b == 'O' {
				t.esc = 2
			} else {
				t.esc = 0
			}
			continue
		case 2:
			if b >= 0x40 && b <= 0x7e {
				t.esc = 0
			}
			continue
		}
		if b == 0x1b {
			t.esc = 1
			continue
		}
		if b == '\n' && t.lastCR {
			t.lastCR = false
			continue
		}
		t.lastCR = false
		switch b {
		case '\r', '\n':
			t.lastCR = b == '\r'
			t.emitLocked("\r\n")
			line := string(t.line)
			t.line = t.line[:0]
			closeNow = t.handleLineLocked(line)
		case 0x7f, 0x08:
			if len(t.line) > 0 {
				_, size := utf8.DecodeLastRune(t.line)
				if size <= 0 {
					size = 1
				}
				t.line = t.line[:len(t.line)-size]
				t.emitLocked("\b \b")
			}
		case 0x03:
			t.line = t.line[:0]
			t.emitLocked("^C\r\n")
			t.promptLocked()
		case 0x04:
			if len(t.line) == 0 {
				t.emitLocked("\r\nbye (Ctrl-D)\r\n")
				t.closed = true
				closeNow = true
			}
		case '\t':
			t.line = append(t.line, ' ', ' ', ' ', ' ')
			t.emitLocked("    ")
		default:
			if b < 0x20 {
				continue
			}
			t.line = append(t.line, b)
			t.emitLocked(string([]byte{b}))
		}
	}
	t.mu.Unlock()
	if closeNow {
		if t.onExit != nil {
			t.onExit()
		} else {
			_ = t.ch.Close()
		}
	}
}

// ---------------------------------------------------------------------------
// Rooted SFTP handlers over the real OS filesystem under root.
// ---------------------------------------------------------------------------

type fsHandler struct {
	root string
	log  *eventLogger
	sess string
}

var (
	_ sftp.FileReader       = (*fsHandler)(nil)
	_ sftp.FileWriter       = (*fsHandler)(nil)
	_ sftp.OpenFileWriter   = (*fsHandler)(nil)
	_ sftp.FileCmder        = (*fsHandler)(nil)
	_ sftp.FileLister       = (*fsHandler)(nil)
	_ sftp.LstatFileLister  = (*fsHandler)(nil)
	_ sftp.RealPathFileLister = (*fsHandler)(nil)
)

type listerAt []os.FileInfo

func (l listerAt) ListAt(ls []os.FileInfo, offset int64) (int, error) {
	if offset >= int64(len(l)) {
		return 0, io.EOF
	}
	n := copy(ls, l[offset:])
	if n < len(ls) {
		return n, io.EOF
	}
	return n, nil
}

func (h *fsHandler) logOp(op, p, target, detail, mode string, size int64, names []string, err error) {
	ev := logEvent{Event: op, Session: h.sess, Path: p, Target: target, Detail: detail, Mode: mode, Bytes: size, Names: names}
	if err != nil {
		ev.Error = err.Error()
	}
	h.log.event(ev)
}

// resolve maps a POSIX SFTP path to a path under root; refuses anything that
// would escape root.
func (h *fsHandler) resolve(p string) (local string, rel string, err error) {
	clean := path.Clean("/" + strings.ReplaceAll(p, "\\", "/"))
	rel = strings.TrimPrefix(clean, "/")
	local = filepath.Join(h.root, filepath.FromSlash(rel))
	inside, relErr := filepath.Rel(h.root, local)
	if relErr != nil || inside == ".." || strings.HasPrefix(inside, ".."+string(os.PathSeparator)) {
		return "", clean, &os.PathError{Op: "resolve", Path: p, Err: os.ErrPermission}
	}
	return local, clean, nil
}

func (h *fsHandler) open(r *sftp.Request) (*os.File, error) {
	local, clean, err := h.resolve(r.Filepath)
	if err != nil {
		h.logOp("sftp_open", clean, "", "", "", 0, nil, err)
		return nil, err
	}
	p := r.Pflags()
	flag := os.O_RDONLY
	switch {
	case p.Read && p.Write:
		flag = os.O_RDWR
	case p.Write || p.Append || p.Creat || p.Trunc:
		flag = os.O_WRONLY
	}
	if p.Append {
		flag |= os.O_APPEND
	}
	if p.Creat {
		flag |= os.O_CREATE
	}
	if p.Trunc {
		flag |= os.O_TRUNC
	}
	if p.Excl {
		flag |= os.O_EXCL
	}
	f, err := os.OpenFile(local, flag, 0o644)
	flags := fmt.Sprintf("read=%v write=%v append=%v creat=%v trunc=%v excl=%v", p.Read, p.Write, p.Append, p.Creat, p.Trunc, p.Excl)
	h.logOp("sftp_open", clean, "", flags, "", 0, nil, err)
	return f, err
}

func (h *fsHandler) Fileread(r *sftp.Request) (io.ReaderAt, error) {
	return h.open(r)
}

func (h *fsHandler) Filewrite(r *sftp.Request) (io.WriterAt, error) {
	return h.open(r)
}

func (h *fsHandler) OpenFile(r *sftp.Request) (sftp.WriterAtReaderAt, error) {
	return h.open(r)
}

func (h *fsHandler) Filelist(r *sftp.Request) (sftp.ListerAt, error) {
	local, clean, err := h.resolve(r.Filepath)
	if err != nil {
		h.logOp("sftp_list", clean, "", r.Method, "", 0, nil, err)
		return nil, err
	}
	switch r.Method {
	case "List":
		entries, err := os.ReadDir(local)
		if err != nil {
			h.logOp("sftp_listdir", clean, "", "", "", 0, nil, err)
			return nil, err
		}
		infos := make([]os.FileInfo, 0, len(entries))
		names := make([]string, 0, len(entries))
		for _, entry := range entries {
			if info, infoErr := entry.Info(); infoErr == nil {
				infos = append(infos, info)
				names = append(names, info.Name())
			}
		}
		sort.Slice(infos, func(i, j int) bool { return infos[i].Name() < infos[j].Name() })
		sort.Strings(names)
		h.logOp("sftp_listdir", clean, "", "", "", 0, names, nil)
		return listerAt(infos), nil
	case "Stat", "Lstat":
		var info os.FileInfo
		if r.Method == "Lstat" || r.Method == "Stat" {
			info, err = os.Lstat(local)
		}
		if err == nil && info != nil {
			mode := "-"
			if info.IsDir() {
				mode = "d"
			}
			mode += info.Mode().Perm().String()
			h.logOp("sftp_"+strings.ToLower(r.Method), clean, "", "", mode, info.Size(), nil, nil)
			return listerAt{info}, nil
		}
		h.logOp("sftp_"+strings.ToLower(r.Method), clean, "", "", "", 0, nil, err)
		return nil, err
	}
	err = fmt.Errorf("unsupported filelist method: %s", r.Method)
	h.logOp("sftp_list", clean, "", r.Method, "", 0, nil, err)
	return nil, err
}

func (h *fsHandler) RealPath(p string) (string, error) {
	clean := path.Clean("/" + strings.ReplaceAll(p, "\\", "/"))
	h.logOp("sftp_realpath", p, "", "=> "+clean, "", 0, nil, nil)
	return clean, nil
}

// Lstat implements sftp.LstatFileLister so LSTAT on a path is logged/failed
// the same way as our rooted Filelist "Lstat" branch.
func (h *fsHandler) Lstat(r *sftp.Request) (sftp.ListerAt, error) {
	r.Method = "Lstat"
	return h.Filelist(r)
}

func (h *fsHandler) Filecmd(r *sftp.Request) error {
	clean := path.Clean("/" + strings.ReplaceAll(r.Filepath, "\\", "/"))
	local, _, err := h.resolve(r.Filepath)
	if err != nil {
		h.logOp("sftp_"+strings.ToLower(r.Method), clean, "", "", "", 0, nil, err)
		return err
	}
	switch r.Method {
	case "Setstat":
		attrs := r.Attributes()
		af := r.AttrFlags()
		applied := ""
		if af.Size {
			err = os.Truncate(local, int64(attrs.Size))
			applied += fmt.Sprintf("size=%d ", attrs.Size)
		}
		if err == nil && af.Permissions {
			mode := os.FileMode(attrs.Mode & 0o7777)
			err = os.Chmod(local, mode)
			applied += fmt.Sprintf("perm=%04o ", mode)
		}
		if err == nil && af.Acmodtime {
			err = os.Chtimes(local, attrs.AccessTime(), attrs.ModTime())
			applied += "times=set "
		}
		h.logOp("sftp_setstat", clean, "", strings.TrimSpace(applied), fmt.Sprintf("%04o", attrs.Mode&0o7777), int64(attrs.Size), nil, err)
		return err
	case "Rename", "PosixRename":
		targetClean := path.Clean("/" + strings.ReplaceAll(r.Target, "\\", "/"))
		localTo, _, terr := h.resolve(r.Target)
		if terr == nil {
			err = os.Rename(local, localTo)
			// The Host sends Rename with OVERWRITE; emulate overwrite by
			// removing an existing file target and retrying once.
			if err != nil {
				if _, statErr := os.Lstat(localTo); statErr == nil {
					if rmErr := os.Remove(localTo); rmErr == nil {
						err = os.Rename(local, localTo)
					}
				}
			}
		} else {
			err = terr
		}
		h.logOp("sftp_rename", clean, targetClean, r.Method, "", 0, nil, err)
		return err
	case "Rmdir":
		err = os.Remove(local)
		h.logOp("sftp_rmdir", clean, "", "", "", 0, nil, err)
		return err
	case "Remove":
		err = os.Remove(local)
		h.logOp("sftp_remove", clean, "", "", "", 0, nil, err)
		return err
	case "Mkdir":
		err = os.Mkdir(local, 0o755)
		h.logOp("sftp_mkdir", clean, "", "", "", 0, nil, err)
		return err
	}
	err = fmt.Errorf("unsupported filecmd: %s", r.Method)
	h.logOp("sftp_"+strings.ToLower(r.Method), clean, r.Target, "", "", 0, nil, err)
	return err
}

func serveSFTP(channel ssh.Channel, state *eventLogger, root, sess string) {
	state.event(logEvent{Event: "sftp_subsystem_start", Session: sess})
	handler := &fsHandler{root: root, log: state, sess: sess}
	server := sftp.NewRequestServer(channel, sftp.Handlers{
		FileGet:  handler,
		FilePut:  handler,
		FileCmd:  handler,
		FileList: handler,
	})
	err := server.Serve()
	if errors.Is(err, io.EOF) {
		err = nil
	}
	status := uint32(0)
	if err != nil {
		status = 1
		state.event(logEvent{Event: "sftp_subsystem_error", Session: sess, Detail: err.Error()})
	}
	_, _ = channel.SendRequest("exit-status", false, ssh.Marshal(struct{ Status uint32 }{status}))
	_ = server.Close()
	state.event(logEvent{Event: "sftp_subsystem_end", Session: sess})
}

// ---------------------------------------------------------------------------
// SSH session plumbing.
// ---------------------------------------------------------------------------

type ptyRequestPayload struct {
	Term   string
	Cols   uint32
	Rows   uint32
	Width  uint32
	Height uint32
	Modes  string
}

type windowChangePayload struct {
	Cols   uint32
	Rows   uint32
	Width  uint32
	Height uint32
}

func handleSession(newChannel ssh.NewChannel, state *eventLogger, root string, counter *atomic.Int64) {
	channel, requests, err := newChannel.Accept()
	if err != nil {
		log.Printf("session accept failed: %v", err)
		return
	}
	sess := fmt.Sprintf("session-%d", counter.Add(1))
	defer channel.Close()

	term := &terminal{ch: channel, state: state, cols: 80, rows: 24, sess: sess}
	started := make(chan struct{})
	var startedOnce sync.Once
	sftpStarted := make(chan struct{})
	var sftpOnce sync.Once
	reqDone := make(chan struct{})

	go func() {
		defer close(reqDone)
		for req := range requests {
			ok := false
			switch req.Type {
			case "pty-req":
				var payload ptyRequestPayload
				if err := ssh.Unmarshal(req.Payload, &payload); err == nil {
					cols, rows := int(payload.Cols), int(payload.Rows)
					state.event(logEvent{Event: "ssh_pty_req", Session: sess, Detail: payload.Term, Cols: cols, Rows: rows})
					term.mu.Lock()
					term.cols, term.rows = cols, rows
					term.mu.Unlock()
					ok = true
				}
			case "window-change":
				var payload windowChangePayload
				if err := ssh.Unmarshal(req.Payload, &payload); err == nil {
					cols, rows := int(payload.Cols), int(payload.Rows)
					state.event(logEvent{Event: "ssh_window_change", Session: sess, Cols: cols, Rows: rows})
					term.resize(cols, rows)
					ok = true
				}
			case "env", "signal":
				ok = true
			case "shell":
				state.event(logEvent{Event: "ssh_shell_start", Session: sess})
				ok = true
				startedOnce.Do(func() { close(started) })
				go term.start()
			case "subsystem":
				var payload struct{ Name string }
				if err := ssh.Unmarshal(req.Payload, &payload); err == nil && payload.Name == "sftp" {
					state.event(logEvent{Event: "ssh_subsystem_request", Session: sess, Detail: payload.Name})
					ok = true
					sftpOnce.Do(func() { close(sftpStarted) })
				} else {
					state.event(logEvent{Event: "ssh_subsystem_rejected", Session: sess, Detail: payload.Name})
				}
			case "exec":
				var payload struct{ Command string }
				if err := ssh.Unmarshal(req.Payload, &payload); err == nil {
					state.event(logEvent{Event: "ssh_exec_request", Session: sess, Detail: payload.Command})
					ok = true
					go func(cmd string) {
						out := runExecCommand(cmd)
						_, _ = io.WriteString(channel, out)
						_, _ = channel.SendRequest("exit-status", false, ssh.Marshal(struct{ Status uint32 }{0}))
						_ = channel.Close()
					}(payload.Command)
				}
			}
			if req.WantReply {
				_ = req.Reply(ok, nil)
			}
		}
	}()

	select {
	case <-started:
		// Interactive fixture shell: read keystrokes from the channel.
		term.onExit = func() {
			_, _ = channel.SendRequest("exit-status", false, ssh.Marshal(struct{ Status uint32 }{0}))
			time.Sleep(20 * time.Millisecond)
			_ = channel.Close()
		}
		state.event(logEvent{Event: "ssh_shell_ready", Session: sess})
		buf := make([]byte, 4096)
		for {
			n, readErr := channel.Read(buf)
			if n > 0 {
				term.handleData(buf[:n])
			}
			if readErr != nil {
				if !errors.Is(readErr, io.EOF) {
					state.event(logEvent{Event: "ssh_channel_read_end", Session: sess, Detail: readErr.Error()})
				}
				break
			}
		}
		term.mu.Lock()
		alreadyExited := term.closed
		term.mu.Unlock()
		if !alreadyExited {
			_, _ = channel.SendRequest("exit-status", false, ssh.Marshal(struct{ Status uint32 }{0}))
		}
		state.event(logEvent{Event: "ssh_shell_end", Session: sess})
	case <-sftpStarted:
		// SFTP subsystem owns channel data from here; serve until EOF.
		serveSFTP(channel, state, root, sess)
		<-reqDone
	case <-reqDone:
		// Channel closed (or exec finished) without shell/sftp.
		<-reqDone
	}
}

func runExecCommand(cmd string) string {
	trimmed := strings.TrimSpace(cmd)
	switch trimmed {
	case "hello":
		return "hello from yshell GPUI e2e SSH fixture\n"
	case "rows", "cols", "size":
		return "rows=24 cols=80\n"
	default:
		return "unknown command: " + trimmed + "\n"
	}
}

func handleConn(raw net.Conn, config *ssh.ServerConfig, state *eventLogger, root string, counter *atomic.Int64) {
	defer raw.Close()
	serverConn, chans, reqs, err := ssh.NewServerConn(raw, config)
	if err != nil {
		state.event(logEvent{Event: "ssh_handshake_failed", Detail: err.Error()})
		return
	}
	defer serverConn.Close()
	state.event(logEvent{
		Event:  "ssh_handshake",
		User:   serverConn.User(),
		Client: string(serverConn.ClientVersion()),
		Detail: "server=" + string(serverConn.ServerVersion()),
	})
	go ssh.DiscardRequests(reqs)
	for newChannel := range chans {
		if newChannel.ChannelType() != "session" {
			state.event(logEvent{Event: "ssh_channel_rejected", Detail: newChannel.ChannelType()})
			_ = newChannel.Reject(ssh.UnknownChannelType, "only session channels are supported by the e2e fixture")
			continue
		}
		go handleSession(newChannel, state, root, counter)
	}
}

// ---------------------------------------------------------------------------
// Self-test client (-selftest): proves password auth + pubkey auth + shell +
// SFTP operations against a running fixture before any UI is involved.
// ---------------------------------------------------------------------------

func waitForOutput(get func() string, needle string, timeout time.Duration) error {
	deadline := time.Now().Add(timeout)
	for time.Now().Before(deadline) {
		if strings.Contains(get(), needle) {
			return nil
		}
		time.Sleep(20 * time.Millisecond)
	}
	return fmt.Errorf("timeout waiting for %q in shell output %q", needle, get())
}

func runSelfTest(addr, keyPath, user, password, root string) error {
	fail := func(format string, args ...any) error {
		return fmt.Errorf("SELFTEST FAIL: "+format, args...)
	}

	// --- password auth + fixture shell ---
	passCfg := &ssh.ClientConfig{
		User:            user,
		Auth:            []ssh.AuthMethod{ssh.Password(password)},
		HostKeyCallback: ssh.InsecureIgnoreHostKey(),
		Timeout:         5 * time.Second,
	}
	pc, err := ssh.Dial("tcp", addr, passCfg)
	if err != nil {
		return fail("password auth dial: %v", err)
	}
	defer pc.Close()
	ps, err := pc.NewSession()
	if err != nil {
		return fail("password session: %v", err)
	}
	var outMu sync.Mutex
	var outBuf bytes.Buffer
	readOut := func() string {
		outMu.Lock()
		defer outMu.Unlock()
		return outBuf.String()
	}
	ps.Stdout = writerFunc(func(b []byte) (int, error) {
		outMu.Lock()
		outBuf.Write(b)
		outMu.Unlock()
		return len(b), nil
	})
	ps.Stderr = ps.Stdout
	ps.Stdin = nil
	psStdin, err := ps.StdinPipe()
	if err != nil {
		return fail("stdin pipe: %v", err)
	}
	if err := ps.RequestPty("xterm-256color", 37, 92, ssh.TerminalModes{ssh.ECHO: 1}); err != nil {
		return fail("pty-req: %v", err)
	}
	if err := ps.Shell(); err != nil {
		return fail("shell: %v", err)
	}
	if err := waitForOutput(readOut, prompt, 5*time.Second); err != nil {
		return fail("password shell prompt: %v", err)
	}
	if _, err := io.WriteString(psStdin, "hello\r"); err != nil {
		return err
	}
	if err := waitForOutput(readOut, "hello from yshell GPUI e2e SSH fixture", 5*time.Second); err != nil {
		return fail("shell hello: %v", err)
	}
	if _, err := io.WriteString(psStdin, "rows\r"); err != nil {
		return err
	}
	if err := waitForOutput(readOut, "rows=37 cols=92", 5*time.Second); err != nil {
		return fail("shell rows/cols: %v", err)
	}
	if _, err := io.WriteString(psStdin, "bogus\r"); err != nil {
		return err
	}
	if err := waitForOutput(readOut, "unknown command: bogus", 5*time.Second); err != nil {
		return fail("shell unknown command: %v", err)
	}
	if _, err := io.WriteString(psStdin, "exit\r"); err != nil {
		return err
	}
	done := make(chan error, 1)
	go func() { done <- ps.Wait() }()
	select {
	case werr := <-done:
		// Some x/crypto clients report a missing exit status when the channel
		// closes immediately after `exit`; the shell exchange itself is what
		// this self-test asserts.
		if werr != nil && !strings.Contains(werr.Error(), "without exit status") {
			return fail("shell exit wait: %v", werr)
		}
	case <-time.After(5 * time.Second):
		return fail("shell did not exit after `exit`")
	}
	fmt.Println("SELFTEST PASS: password auth + PTY shell (prompt/echo/hello/rows/cols/unknown/exit)")

	// --- public-key auth + real SFTP subsystem ---
	keyBytes, err := os.ReadFile(keyPath)
	if err != nil {
		return fail("read key: %v", err)
	}
	signer, err := ssh.ParsePrivateKey(keyBytes)
	if err != nil {
		return fail("parse key: %v", err)
	}
	pubCfg := &ssh.ClientConfig{
		User:            user,
		Auth:            []ssh.AuthMethod{ssh.PublicKeys(signer)},
		HostKeyCallback: ssh.InsecureIgnoreHostKey(),
		Timeout:         5 * time.Second,
	}
	kc, err := ssh.Dial("tcp", addr, pubCfg)
	if err != nil {
		return fail("pubkey auth dial: %v", err)
	}
	defer kc.Close()
	sc, err := sftp.NewClient(kc)
	if err != nil {
		return fail("sftp subsystem open: %v", err)
	}
	defer sc.Close()

	infos, err := sc.ReadDir("/")
	if err != nil {
		return fail("readdir /: %v", err)
	}
	var names []string
	for _, info := range infos {
		names = append(names, info.Name())
	}
	fmt.Printf("SELFTEST PASS: sftp readdir / => %v\n", names)

	if _, err := sc.Stat("/welcome.txt"); err != nil {
		return fail("stat /welcome.txt: %v", err)
	}
	welcome, err := sc.Open("/welcome.txt")
	if err != nil {
		return fail("open /welcome.txt: %v", err)
	}
	welcomeBytes, err := io.ReadAll(welcome)
	_ = welcome.Close()
	if err != nil || !bytes.Contains(welcomeBytes, []byte("yshell GPUI E2E SFTP fixture")) {
		return fail("read /welcome.txt: err=%v content=%q", err, welcomeBytes)
	}
	fmt.Printf("SELFTEST PASS: sftp read /welcome.txt (%d bytes)\n", len(welcomeBytes))

	dataDir, err := sc.ReadDir("/data")
	if err != nil || len(dataDir) == 0 {
		return fail("readdir /data: err=%v count=%d", err, len(dataDir))
	}
	readme, err := sc.Open("/data/readme.txt")
	if err != nil {
		return fail("open /data/readme.txt: %v", err)
	}
	readmeBytes, _ := io.ReadAll(readme)
	_ = readme.Close()
	fmt.Printf("SELFTEST PASS: sftp readdir /data (%d entries), read /data/readme.txt (%d bytes)\n", len(dataDir), len(readmeBytes))

	// Upload-style open: WRITE|CREATE|TRUNC at offset 0 via WriteAt (what the Host does on upload).
	up, err := sc.OpenFile("/selftest-upload.txt", os.O_WRONLY|os.O_CREATE|os.O_TRUNC)
	if err != nil {
		return fail("open upload target: %v", err)
	}
	payload := []byte("selftest upload payload through pkg/sftp\n")
	if _, err := up.WriteAt(payload, 0); err != nil {
		_ = up.Close()
		return fail("write upload: %v", err)
	}
	if err := up.Close(); err != nil {
		return fail("close upload: %v", err)
	}
	onDisk, err := os.ReadFile(filepath.Join(root, "selftest-upload.txt"))
	if err != nil || !bytes.Equal(onDisk, payload) {
		return fail("uploaded file on root disk: err=%v content=%q", err, onDisk)
	}
	fmt.Println("SELFTEST PASS: sftp upload (OpenFlags WRITE|CREATE|TRUNC + WriteAt) => root/selftest-upload.txt")

	if err := sc.Mkdir("/selftest-dir"); err != nil {
		return fail("mkdir: %v", err)
	}
	if err := sc.Rename("/selftest-upload.txt", "/selftest-dir/moved.txt"); err != nil {
		return fail("rename: %v", err)
	}
	if _, err := os.Stat(filepath.Join(root, "selftest-dir", "moved.txt")); err != nil {
		return fail("renamed file not on disk: %v", err)
	}
	fmt.Println("SELFTEST PASS: sftp mkdir + rename => root/selftest-dir/moved.txt")

	// Chmod is a Windows no-op for most bits; the server logs the requested
	// mode and the client checks the round-trip does not error.
	if err := sc.Chmod("/selftest-dir/moved.txt", 0o600); err != nil {
		return fail("chmod: %v", err)
	}
	fmt.Println("SELFTEST PASS: sftp chmod (setstat) accepted")

	if err := sc.Remove("/selftest-dir/moved.txt"); err != nil {
		return fail("remove: %v", err)
	}
	if err := sc.RemoveDirectory("/selftest-dir"); err != nil {
		return fail("rmdir: %v", err)
	}
	fmt.Println("SELFTEST PASS: sftp remove + rmdir")
	return nil
}

type writerFunc func([]byte) (int, error)

func (f writerFunc) Write(p []byte) (int, error) { return f(p) }

type readerFunc func([]byte) (int, error)

func (f readerFunc) Read(p []byte) (int, error) { return f(p) }

// ---------------------------------------------------------------------------
// main
// ---------------------------------------------------------------------------

func writeFileAtomic(filePath, contents string) error {
	if err := os.MkdirAll(filepath.Dir(filePath), 0o755); err != nil {
		return err
	}
	tmp := filePath + ".tmp"
	if err := os.WriteFile(tmp, []byte(contents), 0o644); err != nil {
		return err
	}
	return os.Rename(tmp, filePath)
}

func main() {
	root := flag.String("root", "", "SFTP root directory visible as / to clients")
	listenAddr := flag.String("listen", "127.0.0.1:57501", "loopback listen address")
	user := flag.String("user", "gpui-test", "the single accepted SSH username")
	password := flag.String("password", "hunter2", "the single accepted SSH password")
	hostKeyPath := flag.String("host-key", "", "SSH host private key (stable across restarts)")
	authKeys := flag.String("authorized-keys", "", "comma-separated public key files accepted for public-key auth")
	acceptAnyKey := flag.Bool("accept-any-key", false, "accept any public key for -user (test fixture only)")
	logPath := flag.String("log", "", "JSON-lines operation log path")
	portFile := flag.String("port-file", "", "optional file to write the bound port to")
	pidFile := flag.String("pid-file", "", "optional file to write the server PID to")
	fpFile := flag.String("fingerprint-file", "", "optional file to write the host key SHA256 fingerprint to")

	selfTest := flag.Bool("selftest", false, "run built-in password+pubkey+shell+sftp self-test client against -selftest-addr")
	selfTestAddr := flag.String("selftest-addr", "127.0.0.1:57501", "address for -selftest")
	selfTestKey := flag.String("selftest-key", "", "private key file for the pubkey-auth leg of -selftest (default: keys/gpui_e2e_access beside -root)")
	flag.Parse()

	if *root == "" {
		*root = filepath.Join(os.TempDir(), "yshell-ssh-sftp-fixture", "root")
	}
	rootDir, err := filepath.Abs(*root)
	if err != nil {
		log.Fatalf("abs root: %v", err)
	}
	if err := os.MkdirAll(rootDir, 0o755); err != nil {
		log.Fatalf("create root: %v", err)
	}

	if *selfTest {
		key := *selfTestKey
		if key == "" {
			key = filepath.Join(filepath.Dir(rootDir), "keys", "gpui_e2e_access")
		}
		if err := runSelfTest(*selfTestAddr, key, *user, *password, rootDir); err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
		fmt.Println("SELFTEST OK: all fixture checks passed")
		return
	}

	if *hostKeyPath == "" {
		*hostKeyPath = filepath.Join(filepath.Dir(rootDir), "keys", "gpui_e2e_service")
	}
	if *logPath == "" {
		*logPath = filepath.Join(filepath.Dir(rootDir), "logs", "server.log")
	}
	state, err := newEventLogger(*logPath)
	if err != nil {
		log.Fatalf("open log: %v", err)
	}

	hostKeyBytes, err := os.ReadFile(*hostKeyPath)
	if err != nil {
		log.Fatalf("read host key: %v", err)
	}
	hostSigner, err := ssh.ParsePrivateKey(hostKeyBytes)
	if err != nil {
		log.Fatalf("parse host key: %v", err)
	}
	fingerprint := ssh.FingerprintSHA256(hostSigner.PublicKey())
	keyAlgo := hostSigner.PublicKey().Type()
	fmt.Printf("host key: %s %s\n", keyAlgo, fingerprint)
	if *fpFile != "" {
		_ = writeFileAtomic(*fpFile, keyAlgo+" "+fingerprint+"\n")
	}

	var authorized []ssh.PublicKey
	if *authKeys != "" {
		for _, keyFile := range strings.Split(*authKeys, ",") {
			keyFile = strings.TrimSpace(keyFile)
			if keyFile == "" {
				continue
			}
			raw, readErr := os.ReadFile(keyFile)
			if readErr != nil {
				log.Fatalf("read authorized key %s: %v", keyFile, readErr)
			}
			pub, _, _, _, parseErr := ssh.ParseAuthorizedKey(raw)
			if parseErr != nil {
				log.Fatalf("parse authorized key %s: %v", keyFile, parseErr)
			}
			authorized = append(authorized, pub)
		}
	}

	config := &ssh.ServerConfig{
		ServerVersion: "SSH-2.0-yshell_sftp_e2e_fixture",
		MaxAuthTries:  6,
		PasswordCallback: func(conn ssh.ConnMetadata, pass []byte) (*ssh.Permissions, error) {
			userOK := subtle.ConstantTimeCompare([]byte(conn.User()), []byte(*user)) == 1
			passOK := subtle.ConstantTimeCompare(pass, []byte(*password)) == 1
			if userOK && passOK {
				state.event(logEvent{Event: "ssh_auth_ok", User: conn.User(), Detail: "method=password"})
				return &ssh.Permissions{}, nil
			}
			state.event(logEvent{Event: "ssh_auth_failed", User: conn.User(), Detail: "method=password"})
			return nil, fmt.Errorf("password rejected for %q", conn.User())
		},
		PublicKeyCallback: func(conn ssh.ConnMetadata, key ssh.PublicKey) (*ssh.Permissions, error) {
			if conn.User() != *user {
				state.event(logEvent{Event: "ssh_auth_failed", User: conn.User(), Detail: "unexpected username (pubkey)"})
				return nil, fmt.Errorf("fixture only accepts user %q", *user)
			}
			if *acceptAnyKey {
				state.event(logEvent{Event: "ssh_auth_ok", User: conn.User(), Detail: "method=publickey any key " + key.Type()})
				return &ssh.Permissions{}, nil
			}
			for _, authorizedKey := range authorized {
				if bytes.Equal(key.Marshal(), authorizedKey.Marshal()) {
					state.event(logEvent{Event: "ssh_auth_ok", User: conn.User(), Detail: "method=publickey " + key.Type()})
					return &ssh.Permissions{}, nil
				}
			}
			state.event(logEvent{Event: "ssh_auth_failed", User: conn.User(), Detail: "method=publickey unknown key " + key.Type()})
			return nil, errors.New("unknown public key")
		},
	}
	config.AddHostKey(hostSigner)

	listener, err := net.Listen("tcp", *listenAddr)
	if err != nil {
		log.Fatalf("listen %s: %v", *listenAddr, err)
	}
	port := listener.Addr().(*net.TCPAddr).Port
	if *portFile != "" {
		if err := writeFileAtomic(*portFile, strconv.Itoa(port)+"\n"); err != nil {
			log.Fatalf("write port file: %v", err)
		}
	}
	if *pidFile != "" {
		if err := writeFileAtomic(*pidFile, strconv.Itoa(os.Getpid())+"\n"); err != nil {
			log.Fatalf("write pid file: %v", err)
		}
	}
	state.event(logEvent{Event: "server_listen", User: *user, Pid: os.Getpid(), Port: port, Detail: listener.Addr().String() + " root=" + rootDir})
	fmt.Printf("yshell SFTP e2e fixture listening on %s (user=%s, root=%s, pid=%d)\n", listener.Addr().String(), *user, rootDir, os.Getpid())
	fmt.Printf("host key: %s %s\n", keyAlgo, fingerprint)

	sigCh := make(chan os.Signal, 1)
	signal.Notify(sigCh, os.Interrupt, syscall.SIGTERM)
	go func() {
		<-sigCh
		state.event(logEvent{Event: "server_signal_stop"})
		_ = listener.Close()
	}()

	var counter atomic.Int64
	for {
		conn, err := listener.Accept()
		if err != nil {
			if ne, ok := err.(net.Error); ok && ne.Temporary() {
				time.Sleep(20 * time.Millisecond)
				continue
			}
			state.event(logEvent{Event: "server_accept_end", Detail: err.Error()})
			break
		}
		go handleConn(conn, config, state, rootDir, &counter)
	}
	state.event(logEvent{Event: "server_stop"})
}
