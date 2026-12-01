use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;

fn run(program: &str, args: &[&str]) {
    let output = Command::new(program).args(args).output().unwrap_or_else(|error| {
        panic!("Fleet notifications need {program}: {error}; install the macOS Command Line Tools with xcode-select --install")
    });
    assert!(
        output.status.success(),
        "Fleet notification build failed in {program}: {}; check xcode-select -p and reinstall the macOS Command Line Tools if needed",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn text(path: &Path) -> &str {
    path.to_str().expect("UTF-8 build path")
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let source = root.join("app/notifications");
    let logo = root.join("assets/brand/fleet-logo.png");
    println!("cargo:rerun-if-changed={}", source.display());
    println!("cargo:rerun-if-changed={}", logo.display());
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86_64") => "x86_64",
        arch => panic!(
            "Fleet notifications do not support {arch:?}; build for aarch64-apple-darwin or x86_64-apple-darwin on macOS"
        ),
    };
    let out = std::path::PathBuf::from(env::var_os("OUT_DIR").expect("Cargo OUT_DIR"));
    let bundle = out.join("Fleet.app/Contents");
    let resources = bundle.join("Resources");
    fs::create_dir_all(bundle.join("MacOS")).expect("create notification executable folder");
    fs::create_dir_all(&resources).expect("create notification resources folder");
    fs::copy(source.join("Info.plist"), bundle.join("Info.plist"))
        .expect("copy notification metadata");
    run(
        "/usr/bin/xcrun",
        &[
            "swiftc",
            "-O",
            "-swift-version",
            "5",
            "-target",
            &format!("{arch}-apple-macosx11.0"),
            text(&source.join("main.swift")),
            "-o",
            text(&bundle.join("MacOS/fleet-notify")),
        ],
    );
    let iconset = out.join("fleet.iconset");
    fs::create_dir_all(&iconset).expect("create notification iconset");
    for size in [16, 32, 128, 256, 512] {
        for (scale, suffix) in [(1, ""), (2, "@2x")] {
            let pixels = (size * scale).to_string();
            run(
                "/usr/bin/sips",
                &[
                    "-z",
                    &pixels,
                    &pixels,
                    text(&logo),
                    "--out",
                    text(&iconset.join(format!("icon_{size}x{size}{suffix}.png"))),
                ],
            );
        }
    }
    run(
        "/usr/bin/iconutil",
        &[
            "--convert",
            "icns",
            text(&iconset),
            "--output",
            text(&resources.join("fleet.icns")),
        ],
    );
    // UNNotificationSound resolves bundle resources, unlike osascript's system
    // sound lookup. Include the same two sounds rather than silently using default.
    for sound in ["Glass.aiff", "Hero.aiff"] {
        fs::copy(Path::new("/System/Library/Sounds").join(sound), resources.join(sound))
            .unwrap_or_else(|error| panic!("Fleet notifications need the macOS sound {sound}: {error}; check /System/Library/Sounds"));
    }
    run(
        "/usr/bin/codesign",
        &["--force", "--sign", "-", text(&out.join("Fleet.app"))],
    );
}
