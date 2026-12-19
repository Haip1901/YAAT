//! Embeds `assets/helper.dex` (the on-device icon helper) when it exists.
//! If it does not, an empty placeholder is embedded and icons gracefully fall
//! back to letter avatars. See helper/README.md for how to build it.
use std::{env, fs, path::PathBuf};

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let dex = manifest.join("assets").join("helper.dex");
    println!("cargo:rerun-if-changed={}", dex.display());
    println!("cargo:rerun-if-changed=build.rs");

    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("helper.dex");
    if dex.exists() {
        fs::copy(&dex, &out).unwrap();
    } else {
        fs::write(&out, []).unwrap();
        println!("cargo:warning=assets/helper.dex not found: app icons disabled (letter avatars only). See helper/README.md");
    }
    println!("cargo:rustc-env=TK_HELPER_DEX={}", out.display());

    // optional GPU clock reader app (helper/gpu-apk); without it the install button is simply hidden
    let apk = manifest.join("assets").join("yaat-gpu.apk");
    println!("cargo:rerun-if-changed={}", apk.display());
    let apk_out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("yaat-gpu.apk");
    if apk.exists() {
        fs::copy(&apk, &apk_out).unwrap();
    } else {
        fs::write(&apk_out, []).unwrap();
        println!("cargo:warning=assets/yaat-gpu.apk not found: GPU clock app disabled. See helper/gpu-apk/build.sh");
    }
    println!("cargo:rustc-env=TK_GPU_APK={}", apk_out.display());
}
