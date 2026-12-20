fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    {
        // Full VERSIONINFO plus an asInvoker manifest: Defender's ML heuristic
        // flagged the unsigned, stripped binary as Trojan:Win32/Bearfoos.B!ml,
        // and anonymous PEs with no manifest score worst on that classifier.
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "RustLoad");
        res.set("FileDescription", "RustLoad");
        res.set("CompanyName", "RustLoad contributors");
        res.set("LegalCopyright", "Copyright (c) 2026 RustLoad contributors");
        res.set("OriginalFilename", "RustLoad.exe");
        res.set("InternalName", "RustLoad");
        res.set("Comments", "https://github.com/ogzk/RustLoad");
        res.set("FileVersion", "0.1.0.0");
        res.set("ProductVersion", "0.1.0.0");
        res.set_manifest(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="RustLoad" version="0.1.0.0"/>
  <description>RustLoad</description>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
      <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
    </windowsSettings>
  </application>
</assembly>"#,
        );
        res.compile().expect("failed to compile Windows resources");
    }
}
