//! `cargo xtask <command>` — release tooling, all in Rust.
//!
//!   icon <out.ico>                         write the multi-size app icon
//!   msi [--skip-build]                     build target/dist/NovaBar-<ver>-x64.msi (msitools' wixl)
//!   keygen <private-key-file>              create an update signing key (prints the public key)
//!   sign --key <file> --msi <path> --url <https url> [--notes <text>] [--out latest.json]
//!   verify --pubkey <base64> <latest.json> [<msi>]
//!   plugin <crate dir> [--install <data dir>]
//!                                          build a WebAssembly plugin, validate it like
//!                                          the app does, package target/plugins/<id>/

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

/// Workspace version from the root Cargo.toml (`[workspace.package] version`).
fn version() -> Result<String, String> {
    let toml = std::fs::read_to_string(root().join("Cargo.toml")).map_err(|e| e.to_string())?;
    let mut in_pkg = false;
    for line in toml.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_pkg = l == "[workspace.package]";
        } else if in_pkg {
            if let Some(v) = l.strip_prefix("version").and_then(|r| r.trim().strip_prefix('=')) {
                return Ok(v.trim().trim_matches('"').to_owned());
            }
        }
    }
    Err("workspace version not found".into())
}

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned()
}

fn run(cmd: &mut Command) -> Result<(), String> {
    let status = cmd.status().map_err(|e| format!("{:?}: {e}", cmd.get_program()))?;
    status.success().then_some(()).ok_or_else(|| format!("{:?} failed: {status}", cmd.get_program()))
}

/// Build a plugin crate for wasm32, validate it with the app's own loader
/// and package `plugin.json` + `widget.wasm`.
fn plugin(args: &[String]) -> Result<(), String> {
    let dir = PathBuf::from(args.first().ok_or("usage: plugin <crate dir> [--install <data dir>]")?);
    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).map_err(|e| format!("{}: {e}", dir.display()))?;
    let package = manifest
        .lines()
        .find_map(|l| l.trim().strip_prefix("name = ").map(|v| v.trim_matches('"').to_owned()))
        .ok_or("package name not found in Cargo.toml")?;
    run(Command::new(env!("CARGO"))
        .args(["build", "--release", "-p", &package, "--target", "wasm32-unknown-unknown"])
        .current_dir(root()))?;
    let wasm = root().join("target/wasm32-unknown-unknown/release").join(format!("{}.wasm", package.replace('-', "_")));
    let parsed = novabar_plugins::Manifest::parse(
        &std::fs::read_to_string(dir.join("plugin.json")).map_err(|e| format!("plugin.json: {e}"))?,
    )
    .map_err(|e| e.to_string())?;
    let out = root().join("target/plugins").join(&parsed.id);
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    std::fs::copy(dir.join("plugin.json"), out.join("plugin.json")).map_err(|e| e.to_string())?;
    std::fs::copy(&wasm, out.join("widget.wasm")).map_err(|e| e.to_string())?;
    // Same checks as at app start: manifest, no imports, exports, instantiation.
    let loaded = novabar_plugins::load_plugin(&out)?;
    let size = std::fs::metadata(out.join("widget.wasm")).map_err(|e| e.to_string())?.len();
    println!("{}  {}  {} KB  ok", loaded.descriptor.kind, out.display(), size / 1024);
    if let Some(data) = arg_value(args, "--install") {
        let dest = Path::new(&data).join("plugins").join(&parsed.id);
        std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
        for f in ["plugin.json", "widget.wasm"] {
            std::fs::copy(out.join(f), dest.join(f)).map_err(|e| e.to_string())?;
        }
        println!("installed to {} (restart NovaBar)", dest.display());
    }
    Ok(())
}

fn icon(out: &Path) -> Result<(), String> {
    std::fs::write(out, novabar_brand::ico(&novabar_brand::ICO_SIZES)).map_err(|e| e.to_string())
}

/// Remove `<!-- FULLWIX-BEGIN … FULLWIX-END -->` blocks (elements wixl lacks).
fn strip_fullwix(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut skipping = false;
    for line in src.lines() {
        if line.trim_start().starts_with("<!-- FULLWIX-BEGIN") {
            skipping = true;
        }
        if !skipping {
            out.push_str(line);
            out.push('\n');
        }
        if line.trim_start().starts_with("<!-- FULLWIX-END") {
            skipping = false;
        }
    }
    out
}

fn msi(args: &[String]) -> Result<(), String> {
    let root = root();
    let ver = version()?;
    let target = "x86_64-pc-windows-gnu";
    if !args.iter().any(|a| a == "--skip-build") {
        run(Command::new(env!("CARGO")).current_dir(&root).args(["build", "--release", "-p", "novabar-app", "--target", target]))?;
    }
    let exe = root.join("target").join(target).join("release").join("novabar.exe");
    if !exe.exists() {
        return Err(format!("{} not found", exe.display()));
    }
    let dist = root.join("target").join("dist");
    std::fs::create_dir_all(&dist).map_err(|e| e.to_string())?;
    let ico = dist.join("novabar.ico");
    icon(&ico)?;
    let wxs = dist.join("novabar-wixl.wxs");
    let src = std::fs::read_to_string(root.join("wix").join("novabar.wxs")).map_err(|e| e.to_string())?;
    std::fs::write(&wxs, strip_fullwix(&src)).map_err(|e| e.to_string())?;
    let out = dist.join(format!("NovaBar-{ver}-x64.msi"));
    run(Command::new("wixl")
        .args(["-a", "x64", "-D"])
        .arg(format!("Version={ver}"))
        .arg("-D")
        .arg(format!("ExePath={}", exe.display()))
        .arg("-D")
        .arg(format!("IconPath={}", ico.display()))
        .arg("-o")
        .arg(&out)
        .arg(&wxs))
    .map_err(|e| format!("{e} (install msitools/wixl, or build with WiX on Windows)"))?;
    let bytes = std::fs::read(&out).map_err(|e| e.to_string())?;
    println!("{}  {} bytes  sha256 {}", out.display(), bytes.len(), novabar_update::sha256_hex(&bytes));
    Ok(())
}

fn keygen(args: &[String]) -> Result<(), String> {
    let path = args.first().ok_or("usage: keygen <private-key-file>")?;
    if Path::new(path).exists() {
        return Err(format!("{path} exists; refusing to overwrite a signing key"));
    }
    let key = novabar_update::generate_key()?;
    std::fs::write(path, novabar_update::encode_secret_key(&key) + "\n").map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
    }
    println!("Private key written to {path} (keep it secret, never commit it).");
    println!("Build releases with:");
    println!("  NOVABAR_UPDATE_PUBKEY={}", novabar_update::encode_public_key(&key.verifying_key()));
    println!("  NOVABAR_UPDATE_FEED=https://<your host>/latest.json");
    Ok(())
}

fn sign(args: &[String]) -> Result<(), String> {
    let key_path = arg_value(args, "--key").ok_or("--key <file> required")?;
    let msi = arg_value(args, "--msi").ok_or("--msi <path> required")?;
    let url = arg_value(args, "--url").ok_or("--url <https url> required")?;
    let notes = arg_value(args, "--notes").unwrap_or_default();
    let out = arg_value(args, "--out").unwrap_or_else(|| "latest.json".into());
    let key = novabar_update::decode_secret_key(&std::fs::read_to_string(&key_path).map_err(|e| e.to_string())?)?;
    let hash = novabar_update::sha256_hex(&std::fs::read(&msi).map_err(|e| e.to_string())?);
    let m = novabar_update::sign(&key, &version()?, &url, &hash, &notes).map_err(|e| e.to_string())?;
    novabar_update::verify(&m, &key.verifying_key()).map_err(|e| e.to_string())?;
    std::fs::write(&out, serde_json::to_string_pretty(&m).unwrap() + "\n").map_err(|e| e.to_string())?;
    println!("Signed {} v{} → {out}", Path::new(&msi).display(), m.version);
    Ok(())
}

fn verify(args: &[String]) -> Result<(), String> {
    let pubkey = arg_value(args, "--pubkey").ok_or("--pubkey <base64> required")?;
    let rest: Vec<&String> = args.iter().filter(|a| !a.starts_with("--") && **a != pubkey).collect();
    let manifest = rest.first().ok_or("manifest path required")?;
    let key = novabar_update::decode_public_key(&pubkey).map_err(|e| e.to_string())?;
    let m: novabar_update::Manifest =
        serde_json::from_str(&std::fs::read_to_string(manifest).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    novabar_update::verify(&m, &key).map_err(|e| e.to_string())?;
    println!("signature OK for v{}", m.version);
    if let Some(msi) = rest.get(1) {
        let hash = novabar_update::sha256_hex(&std::fs::read(msi).map_err(|e| e.to_string())?);
        if hash != m.sha256 {
            return Err(format!("checksum mismatch: {hash} != {}", m.sha256));
        }
        println!("checksum OK for {msi}");
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (cmd, rest) = args.split_first().map(|(c, r)| (c.as_str(), r)).unwrap_or(("help", &[]));
    let result = match cmd {
        "icon" => rest.first().ok_or_else(|| "usage: icon <out.ico>".to_owned()).and_then(|p| icon(Path::new(p))),
        "msi" => msi(rest),
        "keygen" => keygen(rest),
        "sign" => sign(rest),
        "verify" => verify(rest),
        "plugin" => plugin(rest),
        _ => {
            println!("{}", include_str!("main.rs").lines().take(8).map(|l| l.trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
            Ok(())
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn strips_fullwix_blocks() {
        let s = "doc mentions FULLWIX-BEGIN/END\na\n  <!-- FULLWIX-BEGIN -->\nb\n  <!-- FULLWIX-END -->\nc\n";
        assert_eq!(super::strip_fullwix(s), "doc mentions FULLWIX-BEGIN/END\na\nc\n");
        assert!(super::version().unwrap().split('.').count() == 3);
    }
}
