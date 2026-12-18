//! Compiles `ui/main.slint`. `@koon` is the shared Material You 3 library
//! shipped inside the `koon-m3` crate.
//!
//! Where that library is, in this order:
//!
//! 1. `KOON_M3_UI`, if set (a `…/crates/koon-m3/ui` folder of any checkout);
//! 2. wherever Cargo resolved the `koon-m3` dependency (a git checkout, or a
//!    `[patch]` path), asked with `cargo metadata --offline`, restricted to
//!    the host and target platforms with `--filter-platform` so that crates
//!    only other operating systems need (never downloaded on a fresh CI
//!    runner) are not required;
//! 3. a git checkout under `$CARGO_HOME/git/checkouts` whose revision is the
//!    one `Cargo.lock` pins for `koon-m3`.
//!
//! Nothing is assumed about where a checkout lies on disk.

use std::path::{Path, PathBuf};
use std::process::Command;

/// `<koon-m3 manifest dir>/ui`, if it holds the library.
fn ui_of(manifest_dir: &Path) -> Option<PathBuf> {
    Some(manifest_dir.join("ui")).filter(|d| d.join("koon.slint").is_file())
}

/// Asks `cargo metadata` where `koon-m3` is. Failures are printed as build
/// warnings, so a broken build says why.
fn from_cargo_metadata() -> Option<PathBuf> {
    let cargo = std::env::var_os("CARGO")?;
    let manifest = Path::new(&std::env::var_os("CARGO_MANIFEST_DIR")?).join("Cargo.toml");
    let mut platforms: Vec<String> = ["HOST", "TARGET"].iter().filter_map(|k| std::env::var(k).ok()).collect();
    platforms.dedup();
    let mut command = Command::new(cargo);
    // Offline: the dependency is already fetched, or this build would not be running.
    command.args(["metadata", "--format-version=1", "--offline"]);
    for platform in &platforms {
        command.args(["--filter-platform", platform]);
    }
    let output = match command.arg("--manifest-path").arg(manifest).output() {
        Ok(output) => output,
        Err(err) => {
            println!("cargo:warning=cannot run `cargo metadata`: {err}");
            return None;
        }
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        println!("cargo:warning=`cargo metadata` failed ({}):", output.status);
        for line in stderr.lines() {
            println!("cargo:warning=  {line}");
        }
        return None;
    }
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    let package = metadata["packages"].as_array()?.iter().find(|p| p["name"] == "koon-m3")?;
    ui_of(Path::new(package["manifest_path"].as_str()?).parent()?)
}

/// The commit `Cargo.lock` pins `koon-m3` to (`source = "git+…#<commit>"`).
fn locked_revision() -> Option<String> {
    let lock = std::fs::read_to_string(Path::new(&std::env::var_os("CARGO_MANIFEST_DIR")?).join("Cargo.lock")).ok()?;
    let mut in_koon_m3 = false;
    for line in lock.lines() {
        if line == "[[package]]" {
            in_koon_m3 = false;
        } else if line == "name = \"koon-m3\"" {
            in_koon_m3 = true;
        } else if in_koon_m3 && line.starts_with("source = ") {
            let (_, rev) = line.trim_end_matches('"').rsplit_once('#')?;
            return Some(rev.to_owned());
        }
    }
    None
}

/// Looks in `$CARGO_HOME/git/checkouts/<repo>-<hash>/<short commit>/` for the
/// locked revision of `koon-m3`: where Cargo puts a git dependency it fetched.
fn from_cargo_checkouts() -> Option<PathBuf> {
    let rev = locked_revision()?;
    let home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".cargo")))?;
    for repo in std::fs::read_dir(home.join("git").join("checkouts")).ok()?.flatten() {
        for checkout in std::fs::read_dir(repo.path()).into_iter().flatten().flatten() {
            let name = checkout.file_name().to_string_lossy().into_owned();
            // Cargo names the folder with the first characters of the commit (7 or more).
            if name.len() >= 7
                && rev.starts_with(&name)
                && let Some(ui) = ui_of(&checkout.path().join("crates").join("koon-m3"))
            {
                return Some(ui);
            }
        }
    }
    None
}

fn koon_m3_ui() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("KOON_M3_UI") {
        let dir = PathBuf::from(dir);
        return if dir.join("koon.slint").is_file() {
            Ok(dir)
        } else {
            Err(format!("KOON_M3_UI={} has no koon.slint: it must be a koon-m3 `ui` folder", dir.display()))
        };
    }
    from_cargo_metadata().or_else(from_cargo_checkouts).ok_or_else(|| {
        "cannot find the `ui` folder of the koon-m3 dependency: neither `cargo metadata` nor \
         $CARGO_HOME/git/checkouts (at the revision of Cargo.lock) has it. \
         Set KOON_M3_UI to a koon-m3 `ui` folder (…/crates/koon-m3/ui) to name it yourself."
            .into()
    })
}

fn main() {
    println!("cargo:rerun-if-env-changed=KOON_M3_UI");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=Cargo.lock");
    let koon = koon_m3_ui().unwrap_or_else(|e| panic!("{e}"));
    let config = slint_build::CompilerConfiguration::new()
        .with_library_paths([("koon".to_owned(), koon)].into())
        // The software renderer is the fallback of koon-m3's runtime, and the
        // Fluent style is the one koon-apps builds against.
        .with_style("fluent".into())
        // The UI tests find elements by their accessible labels.
        .with_debug_info(std::env::var("PROFILE").is_ok_and(|p| p == "debug"));
    slint_build::compile_with_config("ui/main.slint", config).expect("the Slint UI compiles");
}
