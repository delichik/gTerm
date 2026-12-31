use std::{collections::BTreeMap, fs, path::Path};

use toml::Value;
use yshell_config::plugins::{
    is_valid_plugin_id, PluginRecord, PluginRegistry, PluginSettings, PluginStore,
    PluginStoreError, PLUGINS_DIR_NAME, REGISTRY_FILE_NAME, SETTINGS_DIR_NAME,
};

fn read_table(path: &Path) -> toml::Table {
    let text = fs::read_to_string(path).expect("read toml file");
    toml::from_str::<toml::Table>(&text).expect("parse toml file")
}

#[test]
fn missing_registry_loads_as_empty_and_stays_out_of_config_toml() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    let mut store = PluginStore::new(root);

    assert_eq!(store.root(), root.join(PLUGINS_DIR_NAME).as_path());
    assert_eq!(
        store.registry_file(),
        root.join(PLUGINS_DIR_NAME).join("state.toml")
    );
    assert_eq!(
        store.settings_dir(),
        root.join(PLUGINS_DIR_NAME).join("settings")
    );

    let registry = store.registry();
    assert_eq!(registry.schema_version, 1);
    assert!(registry.plugins.is_empty());
    assert_eq!(store.load_registry(), PluginRegistry::default());
    assert!(!store.registry_file().exists());
    assert!(!root.join("config.toml").exists());

    store
        .set_enabled("com.example.demo", true)
        .expect("register plugin");
    assert!(store.registry_file().exists());
    assert!(!root.join("config.toml").exists());
    assert!(!root.join("plugins").join("config.toml").exists());
}

#[test]
fn registry_roundtrips_through_plugins_state_file() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    let mut store = PluginStore::new(root);

    store.set_enabled("alpha", true).expect("enable alpha");
    store
        .set_enabled("beta.plugin", false)
        .expect("register beta");
    store.register("gamma_1", true).expect("register gamma");

    let registry = store.registry();
    assert_eq!(registry.plugins.len(), 3);
    assert_eq!(
        registry.plugins.get("alpha"),
        Some(&PluginRecord {
            id: "alpha".to_owned(),
            enabled: true,
        })
    );
    assert!(
        !registry
            .plugins
            .get("beta.plugin")
            .expect("beta record")
            .enabled
    );

    let mut reopened = PluginStore::new(root);
    assert_eq!(reopened.registry(), registry);

    reopened.set_enabled("alpha", false).expect("disable alpha");
    assert!(
        !PluginStore::new(root)
            .registry()
            .plugins
            .get("alpha")
            .expect("alpha record")
            .enabled
    );
    assert_eq!(PluginStore::new(root).load_registry(), reopened.registry());
}

#[test]
fn registry_preserves_unknown_top_level_and_record_fields() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    let plugins_dir = root.join(PLUGINS_DIR_NAME);
    fs::create_dir_all(&plugins_dir).expect("mkdir plugins");
    fs::write(
        plugins_dir.join(REGISTRY_FILE_NAME),
        r#"
schema_version = 1

future_top_level = "keep me"

[future_section]
answer = 42

[plugins.alpha]
id = "alpha"
enabled = true
priority = 7

[plugins.alpha.nested]
mode = "custom"

[plugins.beta]
id = "beta"
enabled = false
tags = ["one", "two"]
"#,
    )
    .expect("write registry");

    let mut store = PluginStore::new(root);
    let registry = store.registry();
    assert_eq!(registry.plugins.len(), 2);
    assert!(registry.plugins.get("alpha").expect("alpha record").enabled);
    assert_eq!(registry.schema_version, 1);

    store.set_enabled("alpha", false).expect("disable alpha");

    let table = read_table(&store.registry_file());
    assert_eq!(
        table.get("future_top_level").and_then(toml::Value::as_str),
        Some("keep me")
    );
    assert_eq!(
        table
            .get("future_section")
            .and_then(toml::Value::as_table)
            .and_then(|section| section.get("answer"))
            .and_then(toml::Value::as_integer),
        Some(42)
    );
    let plugins = table
        .get("plugins")
        .and_then(toml::Value::as_table)
        .expect("plugins table");
    let alpha = plugins
        .get("alpha")
        .and_then(toml::Value::as_table)
        .expect("alpha record");
    assert_eq!(
        alpha.get("enabled").and_then(toml::Value::as_bool),
        Some(false)
    );
    assert_eq!(alpha.get("id").and_then(toml::Value::as_str), Some("alpha"));
    assert_eq!(
        alpha.get("priority").and_then(toml::Value::as_integer),
        Some(7)
    );
    assert_eq!(
        alpha
            .get("nested")
            .and_then(toml::Value::as_table)
            .and_then(|nested| nested.get("mode"))
            .and_then(toml::Value::as_str),
        Some("custom")
    );
    let beta = plugins
        .get("beta")
        .and_then(toml::Value::as_table)
        .expect("beta record");
    assert_eq!(
        beta.get("tags")
            .and_then(toml::Value::as_array)
            .map(|tags| tags.len()),
        Some(2)
    );

    store.remove("beta").expect("remove beta");
    let table = read_table(&store.registry_file());
    let plugins = table
        .get("plugins")
        .and_then(toml::Value::as_table)
        .expect("plugins table");
    assert!(!plugins.contains_key("beta"));
    assert!(plugins.contains_key("alpha"));
    assert_eq!(
        table.get("future_top_level").and_then(toml::Value::as_str),
        Some("keep me")
    );
    let reopened = PluginStore::new(root);
    assert!(reopened.registry().plugins.contains_key("alpha"));
    assert!(!reopened.registry().plugins.contains_key("beta"));
}

#[test]
fn newer_registry_schema_is_tolerated_and_not_downgraded() {
    let temp = tempfile::tempdir().expect("tempdir");
    let plugins_dir = temp.path().join(PLUGINS_DIR_NAME);
    fs::create_dir_all(&plugins_dir).expect("mkdir plugins");
    fs::write(
        plugins_dir.join(REGISTRY_FILE_NAME),
        r#"
schema_version = 7
future = true

[plugins.demo]
id = "demo"
enabled = true
new_field = "x"
"#,
    )
    .expect("write newer registry");

    let mut store = PluginStore::new(temp.path());
    let registry = store.registry();
    assert_eq!(registry.schema_version, 7);
    assert!(registry.plugins.get("demo").expect("demo record").enabled);

    store.set_enabled("demo", false).expect("disable demo");

    let table = read_table(&store.registry_file());
    assert_eq!(
        table
            .get("schema_version")
            .and_then(toml::Value::as_integer),
        Some(7)
    );
    assert_eq!(
        table.get("future").and_then(toml::Value::as_bool),
        Some(true)
    );
    let demo = table
        .get("plugins")
        .and_then(toml::Value::as_table)
        .and_then(|plugins| plugins.get("demo"))
        .and_then(toml::Value::as_table)
        .expect("demo record");
    assert_eq!(
        demo.get("new_field").and_then(toml::Value::as_str),
        Some("x")
    );
    assert_eq!(
        demo.get("enabled").and_then(toml::Value::as_bool),
        Some(false)
    );
}

#[test]
fn corrupt_registry_is_tolerated_and_backed_up_before_rewrite() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    let plugins_dir = root.join(PLUGINS_DIR_NAME);
    fs::create_dir_all(&plugins_dir).expect("mkdir plugins");
    let registry_path = plugins_dir.join(REGISTRY_FILE_NAME);
    let damaged = "this = [is not valid toml";
    fs::write(&registry_path, damaged).expect("write damaged registry");

    let mut store = PluginStore::new(root);
    assert_eq!(store.registry(), PluginRegistry::default());
    assert_eq!(store.load_registry(), PluginRegistry::default());
    assert_eq!(
        fs::read_to_string(&registry_path).expect("read damaged registry"),
        damaged,
        "loading must not rewrite a damaged file"
    );

    store
        .set_enabled("demo", true)
        .expect("write over corrupt registry");
    assert!(store.registry().plugins.get("demo").expect("demo").enabled);
    assert_eq!(PluginStore::new(root).registry().plugins.len(), 1);

    let backups: Vec<_> = fs::read_dir(&plugins_dir)
        .expect("read plugins dir")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".bak"))
        })
        .collect();
    assert_eq!(backups.len(), 1, "corrupt registry should be backed up");
    assert_eq!(
        fs::read_to_string(&backups[0]).expect("read backup"),
        damaged
    );
}

#[test]
fn invalid_plugin_ids_are_rejected_without_touching_disk() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    let mut store = PluginStore::new(root);
    let invalid = [
        "",
        ".",
        "..",
        ".hidden",
        "..escape",
        "a..b",
        "Upper",
        "with space",
        "with/slash",
        "with\\backslash",
        "with:colon",
        "semi;colon",
        "unicode-é",
        "star*",
    ];

    for id in invalid {
        assert!(!is_valid_plugin_id(id), "{id:?} should be invalid");
        assert!(
            matches!(
                store.set_enabled(id, true),
                Err(PluginStoreError::InvalidId(_))
            ),
            "{id:?} should be rejected by set_enabled"
        );
        assert!(
            matches!(store.remove(id), Err(PluginStoreError::InvalidId(_))),
            "{id:?} should be rejected by remove"
        );
        assert!(
            matches!(store.settings_file(id), Err(PluginStoreError::InvalidId(_))),
            "{id:?} should be rejected by settings_file"
        );
        assert!(
            matches!(store.load_settings(id), Err(PluginStoreError::InvalidId(_))),
            "{id:?} should be rejected by load_settings"
        );
        let settings = PluginSettings::default();
        assert!(
            matches!(
                store.save_settings(id, &settings),
                Err(PluginStoreError::InvalidId(_))
            ),
            "{id:?} should be rejected by save_settings"
        );
        assert!(
            matches!(
                store.delete_settings(id),
                Err(PluginStoreError::InvalidId(_))
            ),
            "{id:?} should be rejected by delete_settings"
        );
    }
    assert!(!root
        .join(PLUGINS_DIR_NAME)
        .join(REGISTRY_FILE_NAME)
        .exists());
    assert!(!root.join(PLUGINS_DIR_NAME).join(SETTINGS_DIR_NAME).exists());

    let error = store
        .set_enabled("Bad/Id", true)
        .expect_err("unsafe id should fail");
    assert!(matches!(error, PluginStoreError::InvalidId(_)));
    assert!(error.to_string().contains("invalid plugin id"));

    for id in ["a", "0", "-leading", "_leading", "com.example.my-plugin_1"] {
        assert!(is_valid_plugin_id(id), "{id:?} should be valid");
        store
            .set_enabled(id, true)
            .expect("valid id should be accepted");
    }
    assert!(root
        .join(PLUGINS_DIR_NAME)
        .join(REGISTRY_FILE_NAME)
        .exists());
}

#[test]
fn settings_roundtrip_and_preserve_unknown_fields() {
    let temp = tempfile::tempdir().expect("tempdir");
    let root = temp.path();
    let store = PluginStore::new(root);
    let mut values = BTreeMap::new();
    values.insert(
        "endpoint".to_owned(),
        Value::String("https://example.test".to_owned()),
    );
    values.insert("retries".to_owned(), Value::Integer(3));
    values.insert("enabled".to_owned(), Value::Boolean(true));
    let mut nested = toml::Table::new();
    nested.insert(
        "secret_ref".to_owned(),
        Value::String("secret://plugins/demo/token".to_owned()),
    );
    nested.insert("timeout_ms".to_owned(), Value::Integer(1500));
    values.insert("auth".to_owned(), Value::Table(nested));
    let settings = PluginSettings { values };

    let path = store
        .settings_file("com.example.demo")
        .expect("settings path");
    assert_eq!(
        path,
        root.join(PLUGINS_DIR_NAME)
            .join(SETTINGS_DIR_NAME)
            .join("com.example.demo.toml")
    );
    store
        .save_settings("com.example.demo", &settings)
        .expect("save settings");
    assert!(path.exists());
    assert!(!root.join("config.toml").exists());

    let raw = read_table(&path);
    assert!(
        !raw.contains_key("values"),
        "settings values are stored as the top-level table"
    );
    assert_eq!(
        raw.get("endpoint").and_then(toml::Value::as_str),
        Some("https://example.test")
    );
    assert_eq!(
        raw.get("auth")
            .and_then(toml::Value::as_table)
            .and_then(|auth| auth.get("secret_ref"))
            .and_then(toml::Value::as_str),
        Some("secret://plugins/demo/token")
    );

    let loaded = store
        .load_settings("com.example.demo")
        .expect("load settings");
    assert_eq!(loaded, settings);

    // Unknown/new fields written by another version survive load -> edit -> save.
    fs::write(
        &path,
        r#"
endpoint = "https://old.test"
retries = 1
future_flag = true

[future_section]
color = "blue"
"#,
    )
    .expect("write settings with unknown fields");
    let mut loaded = store
        .load_settings("com.example.demo")
        .expect("load settings with unknown fields");
    assert_eq!(
        loaded.get("future_flag").and_then(toml::Value::as_bool),
        Some(true)
    );
    assert!(loaded.values.contains_key("future_section"));
    loaded
        .values
        .insert("retries".to_owned(), Value::Integer(5));
    store
        .save_settings("com.example.demo", &loaded)
        .expect("save edited settings");

    let roundtrip = store
        .load_settings("com.example.demo")
        .expect("reload settings");
    assert_eq!(
        roundtrip.get("retries").and_then(toml::Value::as_integer),
        Some(5)
    );
    assert_eq!(
        roundtrip.get("future_flag").and_then(toml::Value::as_bool),
        Some(true)
    );
    let future_section = roundtrip
        .get("future_section")
        .and_then(toml::Value::as_table)
        .expect("future section preserved");
    assert_eq!(
        future_section.get("color").and_then(toml::Value::as_str),
        Some("blue")
    );
}

#[test]
fn corrupt_settings_returns_error_instead_of_panicking() {
    let temp = tempfile::tempdir().expect("tempdir");
    let store = PluginStore::new(temp.path());
    let path = store.settings_file("demo").expect("settings path");
    fs::create_dir_all(path.parent().expect("settings parent")).expect("mkdir settings");
    fs::write(&path, "broken = [").expect("write corrupt settings");

    let error = store
        .load_settings("demo")
        .expect_err("corrupt settings should be reported");
    assert!(matches!(error, PluginStoreError::Parse { .. }));
    assert!(error.to_string().contains("failed to parse"));

    // Saving a fresh value over a damaged file recovers it.
    let mut settings = PluginSettings::default();
    settings.insert("ok", Value::Boolean(true));
    store
        .save_settings("demo", &settings)
        .expect("overwrite corrupt settings");
    assert_eq!(
        store
            .load_settings("demo")
            .expect("load recovered settings"),
        settings
    );
}

#[test]
fn settings_listing_and_deletion_are_safe_and_idempotent() {
    let temp = tempfile::tempdir().expect("tempdir");
    let store = PluginStore::new(temp.path());
    let settings_dir = store.settings_dir();

    assert_eq!(
        store.list_settings_ids().expect("list before settings dir"),
        Vec::<String>::new()
    );
    fs::create_dir_all(&settings_dir).expect("mkdir settings");

    let mut settings = PluginSettings::default();
    settings.insert("n", Value::Integer(1));
    store.save_settings("alpha", &settings).expect("save alpha");
    store
        .save_settings("beta_2", &settings)
        .expect("save beta_2");
    fs::write(settings_dir.join("BadName.toml"), "x = 1\n").expect("write invalid id file");
    fs::write(settings_dir.join("note.txt"), "x").expect("write non-toml file");
    fs::write(settings_dir.join(".hidden.toml"), "x = 1\n").expect("write hidden file");
    fs::write(settings_dir.join("alpha.toml.tmp"), "x = 1\n").expect("write temp file");
    fs::create_dir_all(settings_dir.join("nested.toml")).expect("mkdir nested.toml");

    assert_eq!(
        store.list_settings_ids().expect("list settings"),
        vec!["alpha".to_owned(), "beta_2".to_owned()]
    );

    let missing_path = store.settings_file("missing").expect("missing path");
    assert_eq!(
        store.load_settings("missing").expect("missing settings"),
        PluginSettings::default()
    );
    assert!(
        !missing_path.exists(),
        "loading missing settings must not create a file"
    );

    store.delete_settings("beta_2").expect("delete existing");
    assert!(!settings_dir.join("beta_2.toml").exists());
    store
        .delete_settings("beta_2")
        .expect("delete missing is idempotent");
    store
        .delete_settings("never-existed")
        .expect("delete never existing");
    assert_eq!(
        store.list_settings_ids().expect("list after delete"),
        vec!["alpha".to_owned()]
    );
}

#[test]
fn saves_replace_files_without_leaving_temp_files() {
    let temp = tempfile::tempdir().expect("tempdir");
    let mut store = PluginStore::new(temp.path());
    store.set_enabled("demo", true).expect("register demo");
    store.set_enabled("demo", false).expect("disable demo");

    let mut settings = PluginSettings::default();
    settings.insert("attempt", Value::Integer(1));
    store
        .save_settings("demo", &settings)
        .expect("save first settings");
    settings.insert("attempt", Value::Integer(2));
    store
        .save_settings("demo", &settings)
        .expect("save second settings");

    let tmp_candidates = [
        store.root().join("state.toml.tmp"),
        store.registry_file().with_extension("toml.tmp"),
        store.settings_dir().join("demo.toml.tmp"),
        store
            .settings_file("demo")
            .expect("settings path")
            .with_extension("toml.tmp"),
    ];
    for tmp in tmp_candidates {
        assert!(
            !tmp.exists(),
            "temporary file {:?} should be renamed away",
            tmp
        );
    }
    assert_eq!(
        store
            .load_settings("demo")
            .expect("load settings")
            .get("attempt")
            .and_then(toml::Value::as_integer),
        Some(2)
    );
    assert!(
        !PluginStore::new(temp.path())
            .registry()
            .plugins
            .get("demo")
            .expect("demo record")
            .enabled
    );

    let mut names: Vec<String> = fs::read_dir(store.root())
        .expect("read plugins dir")
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    assert_eq!(names, vec!["settings".to_owned(), "state.toml".to_owned()]);
}

#[test]
fn error_type_is_display_and_std_error() {
    fn assert_error<T: std::error::Error>() {}
    assert_error::<PluginStoreError>();
}
