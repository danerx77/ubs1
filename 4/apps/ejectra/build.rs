//! Osadza ikonę, informacje o wersji i manifest (nowoczesne kontrolki, DPI).
//! Sprawdzamy system DOCELOWY, więc działa też przy kompilacji skrośnej.

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
      processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
  </dependentAssembly></dependency>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true</dpiAware>
    </windowsSettings>
  </application>
</assembly>"#;

fn main() {
    println!("cargo:rerun-if-changed=ejectra.ico");
    println!("cargo:rerun-if-changed=icons");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    // Numery muszą się zgadzać z `gui/util.rs`.
    res.set_icon_with_id("ejectra.ico", "1");
    res.set_icon_with_id("icons/pendrive.ico", "2");
    res.set_icon_with_id("icons/disk.ico", "3");
    res.set_icon_with_id("icons/card.ico", "4");
    res.set_manifest(MANIFEST);
    res.set("ProductName", "Ejectra");
    res.set("FileDescription", "Ejectra - safe removal of USB devices");
    if let Err(err) = res.compile() {
        println!("cargo:warning=Nie udalo sie osadzic zasobow: {err}");
    }
}
