#![allow(clippy::uninlined_format_args)]

extern crate bindgen;
extern crate semver;

use cmake::Config;
use std::env;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;

fn main() {
    let target = env::var("TARGET").unwrap();
    // Link C++ standard library
    if let Some(cpp_stdlib) = get_cpp_link_stdlib(&target) {
        println!("cargo:rustc-link-lib=dylib={}", cpp_stdlib);
    }
    // Link macOS Accelerate framework for matrix calculations
    if target.contains("apple") {
        println!("cargo:rustc-link-lib=framework=Accelerate");
        #[cfg(feature = "coreml")]
        {
            println!("cargo:rustc-link-lib=framework=Foundation");
            println!("cargo:rustc-link-lib=framework=CoreML");
        }
        #[cfg(feature = "metal")]
        {
            println!("cargo:rustc-link-lib=framework=Foundation");
            println!("cargo:rustc-link-lib=framework=Metal");
            println!("cargo:rustc-link-lib=framework=MetalKit");
        }
    }

    #[cfg(feature = "coreml")]
    println!("cargo:rustc-link-lib=static=whisper.coreml");

    #[cfg(feature = "openblas")]
    {
        if let Ok(openblas_path) = env::var("OPENBLAS_PATH") {
            println!(
                "cargo::rustc-link-search={}",
                PathBuf::from(openblas_path).join("lib").display()
            );
        }
        if cfg!(windows) {
            println!("cargo:rustc-link-lib=libopenblas");
        } else {
            println!("cargo:rustc-link-lib=openblas");
        }
    }
    #[cfg(feature = "cuda")]
    {
        println!("cargo:rustc-link-lib=cublas");
        println!("cargo:rustc-link-lib=cudart");
        println!("cargo:rustc-link-lib=cublasLt");
        println!("cargo:rustc-link-lib=cuda");
        cfg_if::cfg_if! {
            if #[cfg(target_os = "windows")] {
                let cuda_path = PathBuf::from(env::var("CUDA_PATH").unwrap()).join("lib/x64");
                println!("cargo:rustc-link-search={}", cuda_path.display());
            } else {
                println!("cargo:rustc-link-lib=culibos");
                println!("cargo:rustc-link-search=/usr/local/cuda/lib64");
                println!("cargo:rustc-link-search=/usr/local/cuda/lib64/stubs");
                println!("cargo:rustc-link-search=/opt/cuda/lib64");
                println!("cargo:rustc-link-search=/opt/cuda/lib64/stubs");
            }
        }
    }
    #[cfg(feature = "hipblas")]
    {
        println!("cargo:rustc-link-lib=hipblas");
        println!("cargo:rustc-link-lib=rocblas");
        println!("cargo:rustc-link-lib=amdhip64");

        cfg_if::cfg_if! {
            if #[cfg(target_os = "windows")] {
                panic!("Due to a problem with the last revision of the ROCm 5.7 library, it is not possible to compile the library for the windows environment.\nSee https://github.com/ggerganov/whisper.cpp/issues/2202 for more details.")
            } else {
                println!("cargo:rerun-if-env-changed=HIP_PATH");

                let hip_path = match env::var("HIP_PATH") {
                    Ok(path) =>PathBuf::from(path),
                    Err(_) => PathBuf::from("/opt/rocm"),
                };
                let hip_lib_path = hip_path.join("lib");

                println!("cargo:rustc-link-search={}",hip_lib_path.display());
            }
        }
    }

    #[cfg(feature = "openmp")]
    {
        if target.contains("gnu") {
            println!("cargo:rustc-link-lib=gomp");
        } else if target.contains("apple") {
            println!("cargo:rustc-link-lib=omp");
            println!("cargo:rustc-link-search=/opt/homebrew/opt/libomp/lib");
        }
    }

    println!("cargo:rerun-if-changed=wrapper.h");
    println!("cargo:rerun-if-changed=whisper.cpp/ggml/CMakeLists.txt");

    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let whisper_root = out.join("whisper.cpp");
    const RTE: &str = "ggml/src/ggml-vulkan/vulkan-shaders/rte.glsl";
    println!("cargo:rerun-if-changed=whisper.cpp/{RTE}");

    if !whisper_root.exists() {
        std::fs::create_dir_all(&whisper_root).unwrap();
        fs_extra::dir::copy("./whisper.cpp", &out, &Default::default()).unwrap_or_else(|e| {
            panic!(
                "Failed to copy whisper sources into {}: {}",
                whisper_root.display(),
                e
            )
        });
    } else {
        sync_cached_file(
            &PathBuf::from("whisper.cpp").join(RTE),
            &whisper_root.join(RTE),
        );
        // Keep vendored CMake patches synchronized when Cargo restores a cached OUT_DIR.
        sync_cached_file(
            std::path::Path::new("whisper.cpp/ggml/CMakeLists.txt"),
            &whisper_root.join("ggml").join("CMakeLists.txt"),
        );
    }

    if env::var("WHISPER_DONT_GENERATE_BINDINGS").is_ok() {
        let _: u64 = std::fs::copy("src/bindings.rs", out.join("bindings.rs"))
            .expect("Failed to copy bindings.rs");
    } else {
        // https://github.com/rust-lang/rust-bindgen/issues/2691
        // https://github.com/rust-lang/rust-bindgen/issues/3264
        // https://gitlab.freedesktop.org/gstreamer/gst-plugins-rs/-/issues/779
        let package_msrv = match option_env!("CARGO_PKG_RUST_VERSION") {
            Some(v) if !v.is_empty() => {
                let v = semver::Version::parse(v).expect("Invalid CARGO_PKG_RUST_VERSION");
                bindgen::RustTarget::stable(v.minor, v.patch)
            }
            // as_chunks in utilities.rs requires 1.88+
            _ => bindgen::RustTarget::stable(88, 0),
        }
        .map_err(|v| v.to_string())
        .unwrap();

        let bindings = bindgen::Builder::default()
            .rust_edition(bindgen::RustEdition::Edition2021)
            .rust_target(package_msrv)
            .header("wrapper.h");

        #[cfg(feature = "metal")]
        let bindings = bindings.header("whisper.cpp/ggml/include/ggml-metal.h");
        #[cfg(feature = "vulkan")]
        let bindings = bindings
            .header("whisper.cpp/ggml/include/ggml-vulkan.h")
            .clang_arg("-DGGML_USE_VULKAN=1");

        let bindings = bindings
            .clang_arg("-I./whisper.cpp/")
            .clang_arg("-I./whisper.cpp/include")
            .clang_arg("-I./whisper.cpp/ggml/include")
            .parse_callbacks(Box::new(bindgen::CargoCallbacks::new()))
            .generate();

        match bindings {
            Ok(b) => {
                let out_path = PathBuf::from(env::var("OUT_DIR").unwrap());
                b.write_to_file(out_path.join("bindings.rs"))
                    .expect("Couldn't write bindings!");
            }
            Err(e) => {
                println!("cargo:warning=Unable to generate bindings: {}", e);
                println!("cargo:warning=Using bundled bindings.rs, which may be out of date");
                // copy src/bindings.rs to OUT_DIR
                std::fs::copy("src/bindings.rs", out.join("bindings.rs"))
                    .expect("Unable to copy bindings.rs");
            }
        }
    };

    // stop if we're on docs.rs
    if env::var("DOCS_RS").is_ok() {
        return;
    }

    let mut config = Config::new(&whisper_root);

    config
        .profile("Release")
        .define("BUILD_SHARED_LIBS", "OFF")
        .define("WHISPER_ALL_WARNINGS", "OFF")
        .define("WHISPER_ALL_WARNINGS_3RD_PARTY", "OFF")
        .define("WHISPER_BUILD_TESTS", "OFF")
        .define("WHISPER_BUILD_EXAMPLES", "OFF")
        .very_verbose(true)
        .pic(true);

    if cfg!(target_os = "windows") {
        config.cxxflag("/utf-8");
        println!("cargo:rustc-link-lib=advapi32");
    }

    if target == "aarch64-pc-windows-msvc" {
        // ggml's ARM CPU backend rejects MSVC's cl.exe (missing C/Clang NEON and
        // assembly extensions). Use Ninja + clang-cl for whisper.cpp while
        // keeping default MSVC for the rest of the Rust workspace.
        let host = env::var("HOST").unwrap_or_default();
        if !has_cmake_env_var(&host, &target, "CMAKE_GENERATOR") {
            config.generator("Ninja");
        }
        // ggml uses C++ exceptions, which clang-cl disables by default.
        config.cxxflag("/EHsc");
        let clang_cl = find_clang_cl().unwrap_or_else(|| "clang-cl".to_string());
        for var in [
            "CMAKE_C_COMPILER",
            "CMAKE_CXX_COMPILER",
            "CMAKE_ASM_COMPILER",
        ] {
            if !has_cmake_env_var(&host, &target, var) {
                config.define(var, &clang_cl);
            }
        }
        for var in [
            "CMAKE_C_COMPILER_TARGET",
            "CMAKE_CXX_COMPILER_TARGET",
            "CMAKE_ASM_COMPILER_TARGET",
        ] {
            if !has_cmake_env_var(&host, &target, var) {
                config.define(var, "aarch64-pc-windows-msvc");
            }
        }
        if !has_cmake_env_var(&host, &target, "CMAKE_SYSTEM_PROCESSOR") {
            config.define("CMAKE_SYSTEM_PROCESSOR", "ARM64");
        }
    }

    if cfg!(feature = "coreml") {
        config.define("WHISPER_COREML", "ON");
        config.define("WHISPER_COREML_ALLOW_FALLBACK", "1");
    }

    if cfg!(feature = "cuda") {
        config.define("GGML_CUDA", "ON");
        config.define("CMAKE_POSITION_INDEPENDENT_CODE", "ON");
        config.define("CMAKE_CUDA_FLAGS", "-Xcompiler=-fPIC");
    }

    if cfg!(feature = "hipblas") {
        config.define("GGML_HIP", "ON");
        config.define("CMAKE_C_COMPILER", "hipcc");
        config.define("CMAKE_CXX_COMPILER", "hipcc");
        println!("cargo:rerun-if-env-changed=AMDGPU_TARGETS");
        if let Ok(gpu_targets) = env::var("AMDGPU_TARGETS") {
            config.define("AMDGPU_TARGETS", gpu_targets);
        }
    }

    if cfg!(feature = "vulkan") {
        config.define("GGML_VULKAN", "ON");
        if cfg!(windows) {
            println!("cargo:rerun-if-env-changed=VULKAN_SDK");
            println!("cargo:rustc-link-lib=vulkan-1");
            let vulkan_path = match env::var("VULKAN_SDK") {
                Ok(path) => PathBuf::from(path),
                Err(_) => panic!(
                    "Please install Vulkan SDK and ensure that VULKAN_SDK env variable is set"
                ),
            };
            let vulkan_lib_path = vulkan_path.join("Lib");
            println!("cargo:rustc-link-search={}", vulkan_lib_path.display());
        } else if cfg!(target_os = "macos") {
            println!("cargo:rerun-if-env-changed=VULKAN_SDK");
            println!("cargo:rustc-link-lib=vulkan");
            let vulkan_path = match env::var("VULKAN_SDK") {
                Ok(path) => PathBuf::from(path),
                Err(_) => panic!(
                    "Please install Vulkan SDK and ensure that VULKAN_SDK env variable is set"
                ),
            };
            let vulkan_lib_path = vulkan_path.join("lib");
            println!("cargo:rustc-link-search={}", vulkan_lib_path.display());
        } else {
            println!("cargo:rustc-link-lib=vulkan");
        }
    }

    if cfg!(feature = "openblas") {
        config.define("GGML_BLAS", "ON");
        config.define("GGML_BLAS_VENDOR", "OpenBLAS");
        if env::var("BLAS_INCLUDE_DIRS").is_err() {
            panic!("BLAS_INCLUDE_DIRS environment variable must be set when using OpenBLAS");
        }
        config.define("BLAS_INCLUDE_DIRS", env::var("BLAS_INCLUDE_DIRS").unwrap());
        println!("cargo:rerun-if-env-changed=BLAS_INCLUDE_DIRS");
    }

    if cfg!(feature = "metal") {
        config.define("GGML_METAL", "ON");
        config.define("GGML_METAL_NDEBUG", "ON");
        config.define("GGML_METAL_EMBED_LIBRARY", "ON");
    } else {
        // Metal is enabled by default, so we need to explicitly disable it
        config.define("GGML_METAL", "OFF");
    }

    if cfg!(debug_assertions) || cfg!(feature = "force-debug") {
        // debug builds are too slow to even remotely be usable,
        // so we build with optimizations even in debug mode
        config.define("CMAKE_BUILD_TYPE", "RelWithDebInfo");
        config.cxxflag("-DWHISPER_DEBUG");
    } else {
        // we're in release mode, explicitly set to release mode
        // see also https://codeberg.org/tazz4843/whisper-rs/issues/226
        config.define("CMAKE_BUILD_TYPE", "Release");
    }

    // Allow passing any WHISPER or CMAKE compile flags
    for (key, value) in env::vars() {
        let is_whisper_flag =
            key.starts_with("WHISPER_") && key != "WHISPER_DONT_GENERATE_BINDINGS";
        let is_ggml_flag = key.starts_with("GGML_");
        let is_cmake_flag = key.starts_with("CMAKE_");
        if is_whisper_flag || is_ggml_flag || is_cmake_flag {
            config.define(&key, &value);
        }
    }

    if cfg!(not(feature = "openmp")) {
        config.define("GGML_OPENMP", "OFF");
    }

    if cfg!(feature = "intel-sycl") {
        config.define("BUILD_SHARED_LIBS", "ON");
        config.define("GGML_SYCL", "ON");
        config.define("GGML_SYCL_TARGET", "INTEL");
        config.define("CMAKE_C_COMPILER", "icx");
        config.define("CMAKE_CXX_COMPILER", "icpx");
    }

    clean_stale_cmake_cache(&out.join("build"));
    let destination = config.build();

    add_link_search_path(&out.join("build")).unwrap();

    println!("cargo:rustc-link-search=native={}", destination.display());
    println!("cargo:rerun-if-env-changed=VESTA_SHARED_WHISPER");
    let shared = env::var("VESTA_SHARED_WHISPER").as_deref() == Ok("1");
    if shared {
        assert!(
            env::var("HOST").as_deref() == Ok(target.as_str())
                && target == "x86_64-unknown-linux-gnu"
                && cfg!(feature = "vulkan"),
            "VESTA_SHARED_WHISPER requires a native Linux x86_64 Vulkan build"
        );
        build_vesta_backend(&destination);
    } else if cfg!(feature = "intel-sycl") {
        println!("cargo:rustc-link-lib=whisper");
        println!("cargo:rustc-link-lib=ggml");
        println!("cargo:rustc-link-lib=ggml-base");
        println!("cargo:rustc-link-lib=ggml-cpu");
    } else {
        println!("cargo:rustc-link-lib=static=whisper");
        println!("cargo:rustc-link-lib=static=ggml");
        println!("cargo:rustc-link-lib=static=ggml-base");
        println!("cargo:rustc-link-lib=static=ggml-cpu");
    }
    if cfg!(target_os = "macos") || cfg!(feature = "openblas") {
        println!("cargo:rustc-link-lib=static=ggml-blas");
    }
    if !shared && cfg!(feature = "vulkan") {
        if cfg!(feature = "intel-sycl") {
            println!("cargo:rustc-link-lib=ggml-vulkan");
        } else {
            println!("cargo:rustc-link-lib=static=ggml-vulkan");
        }
    }

    if cfg!(feature = "hipblas") {
        println!("cargo:rustc-link-lib=static=ggml-hip");
    }

    if cfg!(feature = "metal") {
        println!("cargo:rustc-link-lib=static=ggml-metal");
    }

    if cfg!(feature = "cuda") {
        println!("cargo:rustc-link-lib=static=ggml-cuda");
    }

    if cfg!(feature = "openblas") {
        println!("cargo:rustc-link-lib=static=ggml-blas");
    }

    if cfg!(feature = "intel-sycl") {
        println!("cargo:rustc-link-lib=ggml-sycl");
    }

    println!(
        "cargo:WHISPER_CPP_VERSION={}",
        get_whisper_cpp_version(&whisper_root)
            .expect("Failed to read whisper.cpp CMake config")
            .expect("Could not find whisper.cpp version declaration"),
    );

    // for whatever reason this file is generated during build and triggers cargo complaining
    _ = std::fs::remove_file("bindings/javascript/package.json");
}

// Keep the GGML backend registry, CPU fallback and Vulkan shaders together.
// Use the exact PIC archives produced above, never a system GGML installation.
fn build_vesta_backend(out: &std::path::Path) {
    let lib = ["lib", "lib64"]
        .map(|dir| out.join(dir))
        .into_iter()
        .find(|dir| dir.join("libwhisper.a").is_file())
        .expect("Missing installed Whisper archive");
    let exports = out.join("vesta-whisper.map");
    std::fs::write(
        &exports,
        "VESTA_1 { global: whisper_*; ggml_*; local: *; };\n",
    )
    .expect("Cannot write the Whisper symbol map");
    let status = std::process::Command::new("c++")
        .args([
            "-shared",
            "-pthread",
            "-Wl,-z,defs,-z,relro,-z,now,-s,--gc-sections",
            "-Wl,-soname,libvesta-whisper.so",
        ])
        .arg(format!("-Wl,--version-script={}", exports.display()))
        .arg("-Wl,--whole-archive")
        .arg(lib.join("libwhisper.a"))
        .arg("-Wl,--no-whole-archive,--start-group")
        .args(
            [
                "libggml.a",
                "libggml-base.a",
                "libggml-cpu.a",
                "libggml-vulkan.a",
            ]
            .map(|file| lib.join(file)),
        )
        .args(["-Wl,--end-group", "-lvulkan", "-o"])
        .arg(out.join("libvesta-whisper.so"))
        .status()
        .expect("Cannot invoke the C++ linker");
    assert!(
        status.success(),
        "Failed to link the shared Whisper backend"
    );
    println!("cargo:rustc-link-lib=dylib=vesta-whisper");
}

// From https://github.com/alexcrichton/cc-rs/blob/fba7feded71ee4f63cfe885673ead6d7b4f2f454/src/lib.rs#L2462
fn get_cpp_link_stdlib(target: &str) -> Option<&'static str> {
    if target.contains("msvc") {
        None
    } else if target.contains("apple") || target.contains("freebsd") || target.contains("openbsd") {
        Some("c++")
    } else if target.contains("android") {
        Some("c++_shared")
    } else {
        Some("stdc++")
    }
}

fn add_link_search_path(dir: &std::path::Path) -> std::io::Result<()> {
    if dir.is_dir() {
        println!("cargo:rustc-link-search={}", dir.display());
        for entry in std::fs::read_dir(dir)? {
            add_link_search_path(&entry?.path())?;
        }
    }
    Ok(())
}

fn get_whisper_cpp_version(whisper_root: &std::path::Path) -> std::io::Result<Option<String>> {
    let cmake_lists = BufReader::new(File::open(whisper_root.join("CMakeLists.txt"))?);

    for line in cmake_lists.lines() {
        let line = line?;

        if let Some(suffix) = line.strip_prefix(r#"project("whisper.cpp" VERSION "#) {
            let whisper_cpp_version = suffix.trim_end_matches(')');
            return Ok(Some(whisper_cpp_version.into()));
        }
    }

    Ok(None)
}

fn has_cmake_env_var(host: &str, target: &str, var_base: &str) -> bool {
    let kind = if host == target { "HOST" } else { "TARGET" };
    let target_u = target.replace('-', "_");
    [
        format!("{}_{}", var_base, target),
        format!("{}_{}", var_base, target_u),
        format!("{}_{}", kind, var_base),
        var_base.to_string(),
    ]
    .iter()
    .any(|name| env::var_os(name).is_some())
}

fn find_clang_cl() -> Option<String> {
    let normalize =
        |path: &std::path::Path| -> String { path.to_string_lossy().replace('\\', "/") };

    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            for bin in ["clang-cl.exe", "clang-cl"] {
                let candidate = dir.join(bin);
                if candidate.is_file() {
                    return Some(normalize(&candidate));
                }
            }
        }
    }

    if let Some(llvm_dir) = env::var_os("LLVM_INSTALL_DIR") {
        let candidate = PathBuf::from(llvm_dir).join("bin").join("clang-cl.exe");
        if candidate.is_file() {
            return Some(normalize(&candidate));
        }
    }

    for pf_var in ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"] {
        let Some(pf_dir) = env::var_os(pf_var) else {
            continue;
        };
        let pf_path = PathBuf::from(pf_dir);
        let standalone = pf_path.join("LLVM").join("bin").join("clang-cl.exe");
        if standalone.is_file() {
            return Some(normalize(&standalone));
        }

        let vs_root = pf_path.join("Microsoft Visual Studio");
        let Ok(years) = std::fs::read_dir(&vs_root) else {
            continue;
        };
        let mut year_dirs: Vec<PathBuf> = years
            .filter_map(|e| e.ok().map(|entry| entry.path()))
            .filter(|p| p.is_dir())
            .collect();
        year_dirs.sort();
        year_dirs.reverse();

        let llvm_archs: &[&str] = if cfg!(target_arch = "aarch64") {
            &["ARM64", "x64", ""]
        } else {
            &["x64", "", "ARM64"]
        };

        for year_dir in year_dirs {
            let Ok(editions) = std::fs::read_dir(&year_dir) else {
                continue;
            };
            for edition in editions.filter_map(|e| e.ok().map(|entry| entry.path())) {
                let llvm_base = edition.join("VC").join("Tools").join("Llvm");
                for arch in llvm_archs {
                    let bin_dir = if arch.is_empty() {
                        llvm_base.join("bin")
                    } else {
                        llvm_base.join(arch).join("bin")
                    };
                    let candidate = bin_dir.join("clang-cl.exe");
                    if candidate.is_file() {
                        return Some(normalize(&candidate));
                    }
                }
            }
        }
    }

    None
}

fn sync_cached_file(src: &std::path::Path, dst: &std::path::Path) {
    let Ok(src_bytes) = std::fs::read(src) else {
        return;
    };
    let needs_update = match std::fs::read(dst) {
        Ok(dst_bytes) => dst_bytes != src_bytes,
        Err(_) => true,
    };
    if needs_update {
        if let Some(parent) = dst.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(err) = std::fs::write(dst, src_bytes) {
            println!(
                "cargo:warning=Failed to update cached {}: {}",
                dst.display(),
                err
            );
        }
    }
}

fn clean_stale_cmake_cache(build_dir: &std::path::Path) {
    let cache_path = build_dir.join("CMakeCache.txt");
    let Ok(contents) = std::fs::read_to_string(&cache_path) else {
        return;
    };
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
            continue;
        }
        let Some((lhs, rhs)) = trimmed.split_once('=') else {
            continue;
        };
        let key = lhs.split(':').next().unwrap_or("");
        if !(key.starts_with("CMAKE_") && key.ends_with("_COMPILER")) {
            continue;
        }
        let val = rhs.trim();
        if !val.is_empty()
            && !val.ends_with("-NOTFOUND")
            && (val.contains('/') || val.contains('\\'))
            && !std::path::Path::new(val).exists()
        {
            println!(
                "cargo:warning=Removing stale CMake build cache {} because {} is missing ({})",
                build_dir.display(),
                key,
                val
            );
            let _ = std::fs::remove_dir_all(build_dir);
            break;
        }
    }
}
