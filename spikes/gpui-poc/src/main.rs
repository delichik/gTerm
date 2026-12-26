//! Throwaway GPUI probe: native window + an existing yshell-terminal RGBA frame.
//! Not a product UI entry point. See README.md for scope and verification notes.

use std::borrow::Cow;
use std::sync::Arc;

use gpui::{
    App, Bounds, Context, ImageSource, Render, RenderImage, Window, WindowBounds, WindowOptions,
    div, img, prelude::*, px, rgb, size,
};
use gpui_platform::application;
use image::{Frame, ImageBuffer, Rgba};
use yshell_terminal::{
    TerminalFrame, TerminalGrid, TerminalParser, TerminalRenderer, TerminalSnapshot,
};

const SAMPLE: &[u8] =
    b"\x1b[1;36mGPUI 0.3.0 native probe\x1b[0m\r\nCJK: \xE7\xBB\x88\xE7\xAB\xAF\xE6\xB8\xB2\xE6\x9F\x93\r\n\x1b[31mred\x1b[0m  \x1b[32mgreen\x1b[0m  \x1b[34mblue\x1b[0m\r\n";

fn terminal_frame() -> TerminalFrame {
    let mut renderer = TerminalRenderer::with_font_size(18.0);
    let mut parser = TerminalParser::new();
    let mut grid = TerminalGrid::new(56, 10);
    parser.advance(&mut grid, SAMPLE);
    let lines: Vec<_> = (0..grid.rows)
        .map(|row| Cow::Owned(grid.visible_cells(row).unwrap_or(&[]).to_vec()))
        .collect();
    let snapshot = TerminalSnapshot {
        lines,
        cursor: Some((grid.cursor_column, grid.cursor_row)),
        selection: None,
        default_background: None,
    };
    let frame = renderer.render(&snapshot);
    eprintln!(
        "TERMINAL_FRAME {}x{} rgba={}",
        frame.width,
        frame.height,
        frame.rgba.len()
    );
    assert!(frame.width > 0 && frame.height > 0);
    assert_eq!(frame.rgba.len(), (frame.width * frame.height * 4) as usize);
    frame
}

struct GpuiProbe {
    terminal: Arc<RenderImage>,
}

impl Render for GpuiProbe {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .bg(rgb(0x181818))
            .size(px(820.0))
            .text_xl()
            .text_color(rgb(0xffffff))
            .child("GPUI 0.3.0 · native probe")
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(div().size_8().bg(gpui::red()).rounded_md())
                    .child(div().size_8().bg(gpui::green()).rounded_md())
                    .child(div().size_8().bg(gpui::blue()).rounded_md()),
            )
            .child(
                img(ImageSource::from(self.terminal.clone()))
                    .w(px(616.0))
                    .h(px(210.0)),
            )
    }
}

fn main() {
    let frame = terminal_frame();
    // yshell-terminal produces RGBA; gpui 0.3.0 RenderImage consumes BGRA.
    // Without this swap red/blue are visibly reversed (cyan becomes yellow).
    let mut pixels = frame.rgba.clone();
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let buf: ImageBuffer<Rgba<u8>, _> =
        ImageBuffer::from_raw(frame.width, frame.height, pixels).expect("valid RGBA buffer");
    let image = RenderImage::new([Frame::new(buf)]);
    application().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(820.0), px(420.0)), cx);
        let terminal = Arc::new(image);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |_, cx| {
                cx.new(|_| GpuiProbe {
                    terminal: terminal.clone(),
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
