use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        link_clang_runtime();
    }
    tauri_build::build();
}

/// macOS에서 clang의 런타임 라이브러리를 함께 링크한다.
///
/// Whisper(whisper.cpp)의 Metal 코드는 "이 macOS 버전에서 이 기능을 쓸 수 있나"를 실행 중에
/// 확인한다(`@available`). 그 확인에 쓰이는 함수 `__isPlatformVersionAtLeast`가 이 라이브러리에
/// 들어 있는데, Rust는 이를 알아서 링크하지 않는다. 배포 빌드처럼 최소 지원 버전을 낮게 잡으면
/// 그 함수가 실제로 필요해져서, 이 설정이 없으면 "symbol not found"로 링크가 실패한다.
fn link_clang_runtime() {
    let resource_dir = Command::new("clang")
        .arg("--print-resource-dir")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| PathBuf::from(String::from_utf8_lossy(&output.stdout).trim()));
    let Some(resource_dir) = resource_dir else {
        println!("cargo:warning=clang을 찾지 못해 런타임 라이브러리를 링크하지 못했습니다.");
        return;
    };
    let library_dir = resource_dir.join("lib").join("darwin");
    println!("cargo:rustc-link-search=native={}", library_dir.display());
    println!("cargo:rustc-link-lib=static=clang_rt.osx");
}
