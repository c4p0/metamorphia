//! `cargo xtask bundle-ofx [output folder]`: builds the OFX plug-in and lays out its bundle.
#![forbid(unsafe_code)]

use std::{env, error::Error, fs, path::PathBuf, process::Command};

const NAME: &str = "MetaMorphiaOFX";

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args().skip(1);
    if args.next().as_deref() != Some("bundle-ofx") {
        return Err("usage: cargo xtask bundle-ofx [output folder]".into());
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").canonicalize()?;
    let target = env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    // The build runs in another folder.
    let target = std::path::absolute(target)?;
    let output = args.next().map_or_else(|| target.join("ofx"), PathBuf::from);

    let (library, folder) = match (env::consts::OS, env::consts::ARCH) {
        ("linux", "x86_64") => ("libmetamorphia_ofx.so", "Linux-x86-64"),
        (os, arch) => return Err(format!("bundling for {os}/{arch} isn't implemented yet").into()),
    };
    let status = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .current_dir(&root)
        .env("CARGO_TARGET_DIR", &target)
        .args(["build", "--release", "-p", "metamorphia-ofx"])
        .status()?;
    if !status.success() {
        return Err("the plug-in didn't build".into());
    }
    let folder = output.join(format!("{NAME}.ofx.bundle/Contents/{folder}"));
    fs::create_dir_all(&folder)?;
    let plugin = folder.join(format!("{NAME}.ofx"));
    // Copy next to it and rename: overwriting a library that a host has loaded would crash the host.
    let staged = folder.join(format!("{NAME}.ofx.new"));
    fs::copy(target.join("release").join(library), &staged)?;
    fs::rename(&staged, &plugin)?;
    println!("{}", plugin.display());
    Ok(())
}
