fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    println!("cargo:rerun-if-changed=LICENSE");
    println!("cargo:rerun-if-changed=resources/picagil.rc");
    println!("cargo:rerun-if-changed=resources/version.rc");
    println!("cargo:rerun-if-changed=resources/picagil.manifest");
    println!("cargo:rerun-if-changed=resources/picagil.ico");
    // 실행 파일 폴더에 놓인 DLL을 불러오지 않도록 System32에서만 찾게 한다.
    // 이 옵션은 실행 파일이 직접 연결하는 DLL에만 적용되고 그 DLL이 이어서 부르는
    // DLL에는 적용되지 않는다. 그래서 Windows가 위치를 고정하지 않는 DLL은 main이
    // 프로세스 전체의 검색 위치를 제한한 뒤에 불러오도록 지연 로드한다.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    for dll in [
        "d2d1",
        "dwmapi",
        "dwrite",
        "mfplat",
        "mfreadwrite",
        "version",
        "winhttp",
    ] {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{dll}.dll");
    }
    println!("cargo:rustc-link-arg-bins=delayimp.lib");
    embed_resource::compile("resources/picagil.rc", embed_resource::NONE)
        .manifest_required()
        .expect("Windows 리소스 컴파일에 실패했습니다.");
}
