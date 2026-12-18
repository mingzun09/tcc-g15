//! Embed Windows resources in the GUI executable only; no build dependencies required.
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=icons/gaugeIcon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    for name in ["TCC_G15_WINDRES", "WINDRES", "RC"] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo must set OUT_DIR"));
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    fs::copy(root.join("icons/gaugeIcon.ico"), out.join("tcc-g15.ico"))
        .expect("copy the G15 icon to the resource directory");
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let number = ["MAJOR", "MINOR", "PATCH"]
        .map(|part| env::var(format!("CARGO_PKG_VERSION_{part}")).unwrap())
        .join(",");
    let rc = format!(
        r#"1 ICON "tcc-g15.ico"
1 VERSIONINFO
 FILEVERSION {number},0
 PRODUCTVERSION {number},0
 FILEFLAGSMASK 0x3fL
 FILEFLAGS 0
 FILEOS 0x40004L
 FILETYPE 1
 FILESUBTYPE 0
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
  BLOCK "040904b0"
  BEGIN
   VALUE "FileDescription", "G15 Thermal Control\0"
   VALUE "FileVersion", "{version}\0"
   VALUE "InternalName", "tcc-g15-rs\0"
   VALUE "OriginalFilename", "tcc-g15-rs.exe\0"
   VALUE "ProductName", "TCC G15 Rust\0"
   VALUE "ProductVersion", "{version}\0"
  END
 END
 BLOCK "VarFileInfo"
 BEGIN
  VALUE "Translation", 0x409, 1200
 END
END
"#
    );
    fs::write(out.join("tcc-g15.rc"), rc).expect("write the Windows resource script");

    let target = env::var("TARGET").unwrap();
    let gnu = env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu");
    let resource = out.join(if gnu {
        "tcc-g15-resource.o"
    } else {
        "tcc-g15.res"
    });
    let tool = resource_tool(gnu, &target).unwrap_or_else(|| {
        panic!(
            "Windows icon resource compiler not found. For GNU, put windres on PATH or set \
             TCC_G15_WINDRES (or WINDRES) to its executable path. For MSVC, use a Windows SDK \
             developer environment or set RC to rc.exe. No extra Cargo dependency is needed."
        )
    });
    let mut command = Command::new(&tool);
    command.current_dir(&out);
    if gnu {
        if !has_gcc_on_path() {
            let passthrough = out.join("rc-passthrough.cmd");
            fs::write(
                &passthrough,
                "@echo off\r\nfor %%A in (%*) do if exist \"%%~A\" type \"%%~A\"\r\n",
            )
            .expect("write RC passthrough preprocessor");
            command
                .arg("--preprocessor")
                .arg("cmd.exe")
                .arg("--preprocessor-arg")
                .arg("/c")
                .arg("--preprocessor-arg")
                .arg(&passthrough);
        }
        command.args(["--input", "tcc-g15.rc", "--output-format=coff", "--output"]);
        command.arg(&resource);
    } else {
        command
            .arg("/nologo")
            .arg("/fo")
            .arg(&resource)
            .arg("tcc-g15.rc");
    }
    let status = command.status().unwrap_or_else(|error| {
        panic!(
            "Could not run resource compiler {}: {error}",
            tool.display()
        )
    });
    assert!(
        status.success(),
        "Windows resource compiler failed: {status}"
    );

    // A package-wide link argument would also brand wmi_probe and toast_test.
    println!("cargo:rustc-link-arg-bin=tcc-g15-rs={}", resource.display());
}

fn resource_tool(gnu: bool, target: &str) -> Option<PathBuf> {
    let overrides: &[&str] = if gnu {
        &["TCC_G15_WINDRES", "WINDRES"]
    } else {
        &["RC"]
    };
    for name in overrides {
        if let Some(path) = env::var_os(name).filter(|path| !path.is_empty()) {
            return Some(PathBuf::from(path));
        }
    }
    let prefix = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86_64") => "x86_64-w64-mingw32-windres",
        Ok("x86") => "i686-w64-mingw32-windres",
        Ok("aarch64") => "aarch64-w64-mingw32-windres",
        _ => "windres",
    };
    let names: &[&str] = if gnu { &[prefix, "windres"] } else { &["rc"] };
    if let Some(paths) = env::var_os("PATH") {
        for directory in env::split_paths(&paths) {
            if let Some(tool) = tool_in(&directory, names) {
                return Some(tool);
            }
        }
    }
    // rustup's GNU toolchain may include windres even when it is absent from PATH.
    if gnu {
        let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        if let Ok(output) = Command::new(rustc).args(["--print", "sysroot"]).output() {
            if output.status.success() {
                let sysroot = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
                let bin = sysroot.join("lib/rustlib").join(target).join("bin");
                for directory in [&bin, &bin.join("self-contained"), &sysroot.join("bin")] {
                    if let Some(tool) = tool_in(directory, names) {
                        return Some(tool);
                    }
                }
            }
        }
    }
    None
}

fn has_gcc_on_path() -> bool {
    let Some(paths) = env::var_os("PATH") else {
        return false;
    };
    env::split_paths(&paths).any(|dir| tool_in(&dir, &["gcc"]).is_some())
}

fn tool_in(directory: &Path, names: &[&str]) -> Option<PathBuf> {
    names.iter().find_map(|name| {
        [directory.join(format!("{name}.exe")), directory.join(name)]
            .into_iter()
            .find(|path| path.is_file())
    })
}
