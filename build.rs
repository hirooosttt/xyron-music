use std::{env, fs, path::Path};
use windows::core::PCSTR;
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCompile, D3DCOMPILE_OPTIMIZATION_LEVEL3};

fn compile(src: &str, entry: &str, target: &str, out: &str) {
    println!("cargo:rerun-if-changed={src}");
    let code = fs::read(src).unwrap();
    let (e, t) = (format!("{entry}\0"), format!("{target}\0"));
    let (mut blob, mut err) = (None, None);
    let r = unsafe {
        D3DCompile(
            code.as_ptr() as _, code.len(), PCSTR::null(), None, None,
            PCSTR(e.as_ptr()), PCSTR(t.as_ptr()), D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut blob, Some(&mut err),
        )
    };
    if r.is_err() {
        let m = err.map(|b| unsafe {
            String::from_utf8_lossy(std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize())).to_string()
        });
        panic!("{src}:{entry}: {}", m.unwrap_or_default());
    }
    let b = blob.unwrap();
    let bytes = unsafe { std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()) };
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join(out), bytes).unwrap();
}

fn main() {
    compile("src/shaders/batch.hlsl", "vs", "vs_5_0", "batch_vs.cso");
    compile("src/shaders/batch.hlsl", "ps", "ps_5_0", "batch_ps.cso");
    compile("src/shaders/post.hlsl", "vs", "vs_5_0", "post_vs.cso");
    compile("src/shaders/post.hlsl", "ps", "ps_5_0", "post_ps.cso");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("assets/icon.ico");
    r.set("ProductName", "Xyron Music").set("FileDescription", "Xyron Music");
    r.set_manifest(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
<trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security></trustInfo>
<application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
<dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
</windowsSettings></application>
<compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application></compatibility>
</assembly>"#);
    r.compile().unwrap();
}
