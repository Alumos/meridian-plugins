//! Build and packaging tool for this repository.
//!
//! - `cargo xtask build`: compiles every plugin under `plugins/` for `wasm32-wasip2`.
//! - `cargo xtask package [--base-url URL]`: builds, writes one reproducible
//!   `dist/<id>-<version>.tar.gz` per plugin and rewrites `index.json`.
//!
//! A package holds `plugin.toml`, `plugin.wasm`, the `[ui] schema` file, `assets/`
//! and any `LICENSE*`/`NOTICE*`/`README.md` of the plugin directory.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const TARGET: &str = "wasm32-wasip2";
/// Meridian refuses larger packages.
const MAX_ICON_BYTES: u64 = 32 * 1024;
const MAX_PACKAGE_BYTES: u64 = 64 * 1024 * 1024;

type Result<T> = std::result::Result<T, String>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("build") => build(&root()).map(|_| ()),
        Some("package") => package(&root(), flag(&args, "--base-url")),
        _ => Err("用法：cargo xtask build | package [--base-url URL]".to_owned()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("错误：{e}");
            ExitCode::FAILURE
        }
    }
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the repository")
        .to_path_buf()
}

struct Plugin {
    dir: PathBuf,
    crate_name: String,
    manifest: toml::Table,
}

impl Plugin {
    fn meta(&self) -> &toml::Table {
        self.manifest
            .get("plugin")
            .and_then(toml::Value::as_table)
            .expect("checked in load")
    }

    fn str(&self, key: &str) -> Option<&str> {
        self.meta().get(key).and_then(toml::Value::as_str)
    }

    fn id(&self) -> &str {
        self.str("id").unwrap_or_default()
    }

    fn version(&self) -> &str {
        self.str("version").unwrap_or_default()
    }
}

fn read_toml(path: &Path) -> Result<toml::Table> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("读取 {} 失败：{e}", path.display()))?;
    text.parse::<toml::Table>()
        .map_err(|e| format!("{} 格式错误：{e}", path.display()))
}

fn load_plugins(root: &Path) -> Result<Vec<Plugin>> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(root.join("plugins")) else {
        return Ok(out);
    };
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    dirs.sort();
    for dir in dirs {
        if !dir.join("plugin.toml").is_file() {
            continue;
        }
        let manifest = read_toml(&dir.join("plugin.toml"))?;
        let cargo = read_toml(&dir.join("Cargo.toml"))?;
        let crate_name = cargo
            .get("package")
            .and_then(|p| p.get("name"))
            .and_then(toml::Value::as_str)
            .ok_or_else(|| format!("{} 缺少 package.name", dir.display()))?
            .to_owned();
        let plugin = Plugin {
            dir,
            crate_name,
            manifest,
        };
        validate(&plugin)?;
        out.push(plugin);
    }
    Ok(out)
}

fn validate(p: &Plugin) -> Result<()> {
    let where_ = p.dir.display();
    // Meridian 0.1.9 and earlier read manifest assignments one line at a time.
    let path = p.dir.join("plugin.toml");
    let raw =
        fs::read_to_string(&path).map_err(|err| format!("读取 {} 失败：{err}", path.display()))?;
    if let Some(key) = multiline_array_key(&raw) {
        return Err(format!(
            "{where_}/plugin.toml 的 {key} 数组必须写在一行，以兼容旧版 Meridian"
        ));
    }
    if p.manifest
        .get("plugin")
        .and_then(toml::Value::as_table)
        .is_none()
    {
        return Err(format!("{where_}/plugin.toml 缺少 [plugin]"));
    }
    for key in ["id", "name", "version", "license", "description"] {
        if p.str(key).is_none_or(str::is_empty) {
            return Err(format!("{where_}/plugin.toml 缺少 plugin.{key}"));
        }
    }
    if p.str("entry") != Some("plugin.wasm") {
        return Err(format!("{where_}/plugin.toml 的 entry 必须是 plugin.wasm"));
    }
    if let Some(icon) = p.str("icon") {
        let kind = Path::new(icon).extension().and_then(|e| e.to_str());
        let size = fs::metadata(p.dir.join(icon)).map_or(0, |m| m.len());
        if !icon.starts_with("assets/")
            || !matches!(kind, Some("svg" | "png" | "webp"))
            || !(1..=MAX_ICON_BYTES).contains(&size)
        {
            return Err(format!(
                "{where_} 的图标 {icon} 必须是 assets/ 里不超过 32 KB 的 svg、png 或 webp"
            ));
        }
    }
    let id = p.id();
    let ok = |s: &str| {
        !s.starts_with('.')
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
    };
    if !ok(id) || !ok(p.version()) {
        return Err(format!(
            "{where_}：id 与 version 只能用字母、数字和 . - _ +"
        ));
    }
    Ok(())
}

fn multiline_array_key(raw: &str) -> Option<&str> {
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .find_map(|line| {
            let (key, value) = line.split_once('=')?;
            let value = value.trim_start();
            (value.starts_with('[')
                && !value.trim_end().ends_with(']')
                && value
                    .split('#')
                    .next()
                    .is_some_and(|head| !head.trim_end().ends_with(']')))
            .then(|| key.trim())
        })
}

fn build(root: &Path) -> Result<Vec<Plugin>> {
    let plugins = load_plugins(root)?;
    if plugins.is_empty() {
        return Ok(plugins);
    }
    let mut cmd = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned()));
    cmd.current_dir(root)
        .args(["build", "--release", "--target", TARGET])
        .env("RUSTC_WRAPPER", "");
    for p in &plugins {
        cmd.args(["-p", &p.crate_name]);
    }
    let status = cmd.status().map_err(|e| format!("无法运行 cargo：{e}"))?;
    if !status.success() {
        return Err("编译失败".to_owned());
    }
    Ok(plugins)
}

fn package(root: &Path, base_url: Option<String>) -> Result<()> {
    let market = read_toml(&root.join("market.toml"))?;
    let market_str = |k: &str| {
        market
            .get(k)
            .and_then(toml::Value::as_str)
            .map(str::to_owned)
    };
    let base_url = base_url
        .or_else(|| market_str("package_base_url"))
        .ok_or("market.toml 缺少 package_base_url")?;
    let name = market_str("name").unwrap_or_else(|| "Meridian 插件".to_owned());

    let plugins = build(root)?;
    let dist = root.join("dist");
    fs::create_dir_all(&dist).map_err(|e| e.to_string())?;
    let mut entries = Vec::new();
    for p in &plugins {
        let wasm = root
            .join("target")
            .join(TARGET)
            .join("release")
            .join(format!("{}.wasm", p.crate_name.replace('-', "_")));
        let files = package_files(p, &wasm)?;
        let bytes = tar_gz(&files)?;
        if bytes.len() as u64 > MAX_PACKAGE_BYTES {
            return Err(format!("{} 的插件包超过 64 MiB", p.id()));
        }
        let file_name = format!("{}-{}.tar.gz", p.id(), p.version());
        fs::write(dist.join(&file_name), &bytes).map_err(|e| e.to_string())?;
        let sha = hex(&Sha256::digest(&bytes));
        println!("{file_name}  {} KiB  {sha}", bytes.len() / 1024);
        entries.push(index_entry(p, &base_url, &file_name, &sha, bytes.len()));
    }
    let index = json!({ "schema": 1, "name": name, "plugins": entries });
    let mut text = serde_json::to_string_pretty(&index).map_err(|e| e.to_string())?;
    text.push('\n');
    fs::write(root.join("index.json"), &text).map_err(|e| e.to_string())?;
    fs::write(dist.join("index.json"), &text).map_err(|e| e.to_string())?;
    Ok(())
}

/// Archive path → file on disk, sorted.
fn package_files(p: &Plugin, wasm: &Path) -> Result<BTreeMap<String, PathBuf>> {
    let mut files = BTreeMap::new();
    if !wasm.is_file() {
        return Err(format!("找不到 {}，请先编译", wasm.display()));
    }
    files.insert("plugin.toml".to_owned(), p.dir.join("plugin.toml"));
    files.insert("plugin.wasm".to_owned(), wasm.to_path_buf());
    let schema = p
        .manifest
        .get("ui")
        .and_then(|u| u.get("schema"))
        .and_then(toml::Value::as_str);
    if let Some(rel) = schema {
        let path = p.dir.join(rel);
        if !path.is_file() {
            return Err(format!("找不到设置表单 {}", path.display()));
        }
        files.insert(rel.to_owned(), path);
    }
    for entry in fs::read_dir(&p.dir).map_err(|e| e.to_string())?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("LICENSE") || name.starts_with("NOTICE") || name == "README.md" {
            files.insert(name, entry.path());
        }
    }
    collect_dir(&p.dir.join("assets"), "assets", &mut files)?;
    Ok(files)
}

fn collect_dir(dir: &Path, prefix: &str, out: &mut BTreeMap<String, PathBuf>) -> Result<()> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let rel = format!("{prefix}/{name}");
        if path.is_dir() {
            collect_dir(&path, &rel, out)?;
        } else {
            out.insert(rel, path);
        }
    }
    Ok(())
}

/// Same files in, same bytes out: fixed order, timestamps, owners and modes.
fn tar_gz(files: &BTreeMap<String, PathBuf>) -> Result<Vec<u8>> {
    let gz = flate2::GzBuilder::new()
        .mtime(0)
        .write(Vec::new(), flate2::Compression::best());
    let mut tar = tar::Builder::new(gz);
    tar.mode(tar::HeaderMode::Deterministic);
    for (rel, path) in files {
        let data = fs::read(path).map_err(|e| format!("读取 {} 失败：{e}", path.display()))?;
        let mut header = tar::Header::new_ustar();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_mtime(0);
        header.set_uid(0);
        header.set_gid(0);
        header.set_entry_type(tar::EntryType::Regular);
        tar.append_data(&mut header, rel, data.as_slice())
            .map_err(|e| e.to_string())?;
    }
    let mut gz = tar.into_inner().map_err(|e| e.to_string())?;
    gz.flush().map_err(|e| e.to_string())?;
    gz.finish().map_err(|e| e.to_string())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn str_list(table: Option<&toml::Value>, key: &str) -> Vec<String> {
    table
        .and_then(|t| t.get(key))
        .and_then(toml::Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn index_entry(p: &Plugin, base_url: &str, file_name: &str, sha: &str, size: usize) -> Value {
    let meta = p.manifest.get("plugin");
    let perms = p.manifest.get("permissions");
    let s = |k: &str| p.str(k).map(str::to_owned);
    json!({
        "id": p.id(),
        "name": s("name"),
        "version": p.version(),
        "description": s("description"),
        "author": s("author"),
        "license": s("license"),
        "homepage": s("homepage"),
        "api_version": s("api_version").unwrap_or_else(|| "1.0".to_owned()),
        "min_meridian_version": s("min_meridian_version"),
        "capabilities": str_list(meta, "capabilities"),
        "permissions": {
            "http_domains": str_list(perms, "http_domains"),
            "config_domains": str_list(perms, "config_domains"),
            "secrets": str_list(perms, "secrets"),
            "library": str_list(perms, "library"),
        },
        "package_url": format!("{}/{file_name}", base_url.trim_end_matches('/')),
        "sha256": sha,
        "size": size,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_arrays_old_hosts_cannot_read() {
        assert_eq!(
            multiline_array_key("# comment = [\nhttp_domains = [ # comment\n\"a.test\"\n]"),
            Some("http_domains")
        );
        assert_eq!(
            multiline_array_key("http_domains = [\"a.test\"] # comment"),
            None
        );
        assert_eq!(
            multiline_array_key("description = \"[Example]\"\nsecrets = []"),
            None
        );
    }

    #[test]
    fn archives_are_reproducible() {
        let dir = std::env::temp_dir().join(format!("xtask-test-{}", std::process::id()));
        fs::create_dir_all(dir.join("assets")).unwrap();
        fs::write(dir.join("a.txt"), "a").unwrap();
        fs::write(dir.join("assets/b.bin"), [1, 2, 3]).unwrap();
        let mut files = BTreeMap::new();
        files.insert("plugin.toml".to_owned(), dir.join("a.txt"));
        collect_dir(&dir.join("assets"), "assets", &mut files).unwrap();
        let first = tar_gz(&files).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        fs::write(dir.join("a.txt"), "a").unwrap();
        assert_eq!(first, tar_gz(&files).unwrap());
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(first.as_slice()));
        let names: Vec<String> = archive
            .entries()
            .unwrap()
            .map(|e| e.unwrap().path().unwrap().display().to_string())
            .collect();
        assert_eq!(names, ["assets/b.bin", "plugin.toml"]);
        fs::remove_dir_all(dir).ok();
    }
}
