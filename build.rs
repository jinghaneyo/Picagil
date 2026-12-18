fn main() {
    println!("cargo:rerun-if-changed=LICENSE");
    println!("cargo:rerun-if-changed=resources/picagil.rc");
    println!("cargo:rerun-if-changed=resources/version.rc");
    println!("cargo:rerun-if-changed=resources/picagil.manifest");
    println!("cargo:rerun-if-changed=resources/picagil.ico");
    embed_resource::compile("resources/picagil.rc", embed_resource::NONE)
        .manifest_required()
        .expect("Windows 리소스 컴파일에 실패했습니다.");
}
