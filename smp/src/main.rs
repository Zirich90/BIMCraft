//! Compile a selected Rust automation and publish it to BIMCraft's existing plugin manager.
use serde_json::Value;
use std::env;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn plugin_root() -> Result<PathBuf> {
    if let Some(dir) = env::var_os("BIMCRAFT_PLUGINS") {
        if dir.is_empty() {
            return Err("BIMCRAFT_PLUGINS отключает плагины".into());
        }
        return Ok(dir.into());
    }
    if let Some(path) = env::var_os("BIMCRAFT_FAVORITES").filter(|p| !p.is_empty()) {
        return Ok(Path::new(&path).parent().ok_or("Некорректный путь к favorites.json")?.join("plugins"));
    }
    let home = || env::var_os("HOME").filter(|p| !p.is_empty()).map(PathBuf::from);
    let config = if cfg!(windows) {
        env::var_os("APPDATA").filter(|p| !p.is_empty()).map(|p| PathBuf::from(p).join("BIMCraft"))
    } else if cfg!(target_os = "macos") {
        home().map(|p| p.join("Library/Application Support/BIMCraft"))
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty())
            .or_else(|| home().map(|p| p.join(".config")))
            .map(|p| p.join("bimcraft"))
    };
    Ok(config.ok_or("Укажите BIMCRAFT_PLUGINS")?.join("plugins"))
}

fn install(script: &Path, root: &Path) -> Result<()> {
    let mut manifest: Value = serde_json::from_slice(&fs::read(script.join("plugin.json"))?)?;
    let name = script.file_name().and_then(|v| v.to_str()).ok_or("Неверное имя папки")?;
    let id = format!("smp-{name}");
    if manifest["id"].as_str() != Some(&id) {
        return Err(format!("Ожидается id {id}").into());
    }
    let build = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .current_dir(script)
        .args(["build", "--locked", "--lib", "--release", "--target", "wasm32-unknown-unknown", "--message-format=json-render-diagnostics"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::inherit())
        .spawn()?
        .wait_with_output()?;
    if !build.status.success() {
        return Err(format!("Не удалось собрать {id}").into());
    }
    let wasm = String::from_utf8(build.stdout)?
        .lines()
        .filter_map(|s| serde_json::from_str::<Value>(s).ok())
        .filter(|msg| msg["reason"] == "compiler-artifact")
        .find_map(|msg| msg["filenames"].as_array()?.iter().filter_map(Value::as_str).find(|s| s.ends_with(".wasm")).map(PathBuf::from))
        .ok_or("Cargo не сообщил путь к модулю")?;
    let dir = root.join(&id);
    fs::create_dir_all(&dir)?;
    // Publish the module first; a running host always sees a complete manifest/module pair.
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut schema = DefaultHasher::new();
    manifest.to_string().hash(&mut schema);
    let module_name = format!("module-{:016x}.wasm", schema.finish());
    let mut module = tempfile::NamedTempFile::new_in(&dir)?;
    std::io::copy(&mut fs::File::open(wasm)?, &mut module)?;
    module.persist(dir.join(&module_name))?;
    manifest["module"] = module_name.into();
    let mut next = tempfile::NamedTempFile::new_in(&dir)?;
    serde_json::to_writer_pretty(&mut next, &manifest)?;
    next.persist(dir.join("plugin.json"))?;
    println!("{id} → {}", dir.display());
    Ok(())
}

fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let action = args.next().unwrap_or_else(|| "list".into());
    let selected = args.next();
    if args.next().is_some() || !matches!((action.as_str(), selected.as_deref()), ("list", None) | ("install", Some(_))) {
        return Err("Команды: list | install <имя|--all>".into());
    }
    let mut scripts = Vec::new();
    for entry in fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts"))? {
        let path = entry?.path();
        if path.join("plugin.json").is_file() {
            scripts.push(path);
        }
    }
    scripts.sort();
    let mut matched = false;
    for path in scripts {
        let name = path.file_name().and_then(|s| s.to_str()).ok_or("Неверное имя скрипта")?;
        if action == "list" {
            println!("{name}");
        } else if selected.as_deref().is_some_and(|s| s == name || s == "--all") {
            install(&path, &plugin_root()?)?;
            matched = true;
        }
    }
    if action == "install" && !matched {
        return Err("Скрипт не найден".into());
    }
    Ok(())
}
