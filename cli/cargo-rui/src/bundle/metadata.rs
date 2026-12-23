//! Pure metadata generators for cargo rui bundle.
//!
//! Info.plist, .desktop, AppStream, Flatpak manifest and WiX source are
//! rendered from AppMetadata without touching the filesystem, so every
//! generator is testable on every host.

use std::fmt::Write as _;

use crate::json::Json;

use super::config::AppMetadata;

/// Escapes text for XML, plist, AppStream and WiX attribute content.
pub(super) fn xml_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Escapes a value for a Desktop Entry string (section 5 of the spec).
pub(super) fn desktop_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out
}

/// Derives a stable UUID from the application identifier for UpgradeCode.
pub(super) fn upgrade_guid(identifier: &str) -> String {
    let hi = fnv1a64(identifier.as_bytes(), 0xcbf2_9ce4_8422_2325);
    let lo = fnv1a64(identifier.as_bytes(), 0x8422_2325_cbf2_9ce4);
    let mut bytes = [0_u8; 16];
    bytes[..8].copy_from_slice(&hi.to_be_bytes());
    bytes[8..].copy_from_slice(&lo.to_be_bytes());
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{{{:02X}{:02X}{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15],
    )
}

fn fnv1a64(bytes: &[u8], offset: u64) -> u64 {
    let mut hash = offset;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn push_plist_string(out: &mut String, indent: &str, key: &str, value: &str) {
    let _ = writeln!(out, "{indent}<key>{}</key>", xml_escape(key));
    let _ = writeln!(out, "{indent}<string>{}</string>", xml_escape(value));
}

/// Renders the macOS Info.plist for an application bundle.
pub(super) fn render_info_plist(meta: &AppMetadata, icon: Option<&str>) -> String {
    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str("<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n");
    out.push_str("<plist version=\"1.0\">\n");
    out.push_str("<dict>\n");
    push_plist_string(&mut out, "  ", "CFBundleDevelopmentRegion", "en");
    push_plist_string(&mut out, "  ", "CFBundleDisplayName", &meta.name);
    push_plist_string(&mut out, "  ", "CFBundleExecutable", &meta.binary);
    push_plist_string(&mut out, "  ", "CFBundleIdentifier", &meta.identifier);
    push_plist_string(&mut out, "  ", "CFBundleInfoDictionaryVersion", "6.0");
    push_plist_string(&mut out, "  ", "CFBundleName", &meta.name);
    push_plist_string(&mut out, "  ", "CFBundlePackageType", "APPL");
    push_plist_string(&mut out, "  ", "CFBundleShortVersionString", &meta.version);
    if let Some(icon) = icon {
        push_plist_string(&mut out, "  ", "CFBundleIconFile", icon);
    }
    push_plist_string(&mut out, "  ", "CFBundleVersion", &meta.version);
    push_plist_string(&mut out, "  ", "LSMinimumSystemVersion", "11.0");
    if let Some(copyright) = &meta.copyright {
        push_plist_string(&mut out, "  ", "NSHumanReadableCopyright", copyright);
    }
    out.push_str("  <key>NSHighResolutionCapable</key>\n");
    out.push_str("  <true/>\n");
    if !meta.associations.is_empty() {
        out.push_str("  <key>CFBundleDocumentTypes</key>\n");
        out.push_str("  <array>\n");
        for association in &meta.associations {
            let type_name = association.description.as_deref().unwrap_or(&meta.name);
            out.push_str("    <dict>\n");
            push_plist_string(&mut out, "      ", "CFBundleTypeName", type_name);
            push_plist_string(&mut out, "      ", "CFBundleTypeRole", "Editor");
            push_plist_string(&mut out, "      ", "LSHandlerRank", "Owner");
            out.push_str("      <key>CFBundleTypeExtensions</key>\n");
            out.push_str("      <array>\n");
            for extension in &association.extensions {
                let _ = writeln!(out, "        <string>{}</string>", xml_escape(extension));
            }
            out.push_str("      </array>\n");
            out.push_str("    </dict>\n");
        }
        out.push_str("  </array>\n");
    }
    out.push_str("</dict>\n");
    out.push_str("</plist>\n");
    out
}

/// Renders the Linux Desktop Entry file.
pub(super) fn render_desktop_entry(meta: &AppMetadata) -> String {
    let mut out = String::new();
    out.push_str("[Desktop Entry]\n");
    out.push_str("Type=Application\n");
    let _ = writeln!(out, "Name={}", desktop_escape(&meta.name));
    let _ = writeln!(out, "Comment={}", desktop_escape(&meta.description));
    let _ = writeln!(out, "Exec={} %F", meta.binary);
    let _ = writeln!(out, "Icon={}", meta.identifier);
    out.push_str("Terminal=false\n");
    let _ = writeln!(out, "Categories={};", meta.category);
    let mimes: Vec<&str> = meta
        .associations
        .iter()
        .filter_map(|association| association.mime.as_deref())
        .collect();
    if !mimes.is_empty() {
        let _ = writeln!(out, "MimeType={};", mimes.join(";"));
    }
    out.push_str("StartupNotify=true\n");
    out
}

/// Renders the AppStream metainfo document.
pub(super) fn render_appstream(meta: &AppMetadata) -> String {
    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str("<component type=\"desktop-application\">\n");
    let _ = writeln!(out, "  <id>{}</id>", xml_escape(&meta.identifier));
    let _ = writeln!(out, "  <name>{}</name>", xml_escape(&meta.name));
    let _ = writeln!(
        out,
        "  <summary>{}</summary>",
        xml_escape(&meta.description)
    );
    out.push_str("  <metadata_license>CC0-1.0</metadata_license>\n");
    let _ = writeln!(
        out,
        "  <project_license>{}</project_license>",
        xml_escape(&meta.license)
    );
    out.push_str("  <description>\n");
    let _ = writeln!(out, "    <p>{}</p>", xml_escape(&meta.description));
    out.push_str("  </description>\n");
    let _ = writeln!(
        out,
        "  <launchable type=\"desktop-id\">{}.desktop</launchable>",
        xml_escape(&meta.identifier)
    );
    let developer = meta.publisher.as_deref().unwrap_or(&meta.name);
    let _ = writeln!(
        out,
        "  <developer_name>{}</developer_name>",
        xml_escape(developer)
    );
    if let Some(homepage) = &meta.homepage {
        let _ = writeln!(
            out,
            "  <url type=\"homepage\">{}</url>",
            xml_escape(homepage)
        );
    }
    let mimes: Vec<&str> = meta
        .associations
        .iter()
        .filter_map(|association| association.mime.as_deref())
        .collect();
    if !mimes.is_empty() {
        out.push_str("  <provides>\n");
        for mime in mimes {
            let _ = writeln!(out, "    <mediatype>{}</mediatype>", xml_escape(mime));
        }
        out.push_str("  </provides>\n");
    }
    out.push_str("</component>\n");
    out
}

fn json_field(key: &str, value: Json) -> (String, Json) {
    (key.to_string(), value)
}

/// Linux icon installed by the Flatpak module.
pub(super) struct FlatpakIconSpec<'a> {
    /// Staged source file name inside the Flatpak build directory.
    pub(super) file_name: &'a str,
    /// hicolor theme directory derived from the PNG size or "scalable".
    pub(super) hicolor_dir: &'a str,
    /// Icon file extension (png or svg).
    pub(super) extension: &'a str,
}

/// Renders the Flatpak manifest (JSON) that builds the staged host binary.
pub(super) fn render_flatpak_manifest(
    meta: &AppMetadata,
    icon: Option<&FlatpakIconSpec<'_>>,
) -> String {
    let binary = meta.binary.as_str();
    let id = meta.identifier.as_str();
    let mut build_commands = vec![
        format!("install -Dm755 {binary} /app/bin/{binary}"),
        format!("install -Dm644 {id}.desktop /app/share/applications/{id}.desktop"),
        format!("install -Dm644 {id}.metainfo.xml /app/share/metainfo/{id}.metainfo.xml"),
    ];
    let mut sources = vec![
        Json::object(vec![
            json_field("type", Json::string("file")),
            json_field("path", Json::string(binary)),
        ]),
        Json::object(vec![
            json_field("type", Json::string("file")),
            json_field("path", Json::string(format!("{id}.desktop"))),
        ]),
        Json::object(vec![
            json_field("type", Json::string("file")),
            json_field("path", Json::string(format!("{id}.metainfo.xml"))),
        ]),
    ];
    if let Some(icon) = icon {
        build_commands.push(format!(
            "install -Dm644 {} /app/share/icons/hicolor/{}/apps/{id}.{}",
            icon.file_name, icon.hicolor_dir, icon.extension
        ));
        sources.push(Json::object(vec![
            json_field("type", Json::string("file")),
            json_field("path", Json::string(icon.file_name)),
        ]));
    }
    let module = Json::object(vec![
        json_field("name", Json::string(binary)),
        json_field("buildsystem", Json::string("simple")),
        json_field(
            "build-commands",
            Json::array(build_commands.into_iter().map(Json::string).collect()),
        ),
        json_field("sources", Json::array(sources)),
    ]);
    let manifest = Json::object(vec![
        json_field("app-id", Json::string(id)),
        json_field("runtime", Json::string("org.freedesktop.Platform")),
        json_field("runtime-version", Json::string("24.08")),
        json_field("sdk", Json::string("org.freedesktop.Sdk")),
        json_field("command", Json::string(binary)),
        json_field(
            "finish-args",
            Json::array(vec![
                Json::string("--share=ipc"),
                Json::string("--socket=fallback-x11"),
                Json::string("--socket=wayland"),
                Json::string("--device=dri"),
            ]),
        ),
        json_field("modules", Json::array(vec![module])),
    ]);
    format!("{manifest}\n")
}

/// Renders the WiX Toolset v4 source for the MSI installer.
///
/// `arch` is the WiX architecture (`x86`, `x64`, `arm64`) the package is
/// built for; the install folder matches it (`ProgramFilesFolder` for
/// x86, `ProgramFiles64Folder` otherwise).
pub(super) fn render_wix_source(
    meta: &AppMetadata,
    binary_source: &str,
    icon_source: Option<&str>,
    arch: &str,
) -> String {
    let guid = upgrade_guid(&meta.identifier);
    let name = xml_escape(&meta.name);
    let publisher = meta.publisher.as_deref().unwrap_or(&meta.name);
    let manufacturer = xml_escape(publisher);
    let version = xml_escape(&meta.version);
    let binary = xml_escape(&meta.binary);
    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str("<Wix xmlns=\"http://wixtoolset.org/schemas/v4/wxs\">\n");
    let _ = writeln!(
        out,
        "  <Package Name=\"{name}\" Manufacturer=\"{manufacturer}\" Version=\"{version}\" UpgradeCode=\"{guid}\" Language=\"1033\" Scope=\"perMachine\">"
    );
    let _ = writeln!(
        out,
        "    <MajorUpgrade DowngradeErrorMessage=\"A newer version of {name} is already installed.\" />"
    );
    out.push_str("    <MediaTemplate EmbedCab=\"yes\" />\n");
    if let Some(icon) = icon_source {
        let _ = writeln!(
            out,
            "    <Icon Id=\"AppIcon.ico\" SourceFile=\"{}\" />",
            xml_escape(icon)
        );
    }
    let program_files = if arch == "x86" {
        "ProgramFilesFolder"
    } else {
        "ProgramFiles64Folder"
    };
    let _ = writeln!(out, "    <StandardDirectory Id=\"{program_files}\">");
    let _ = writeln!(
        out,
        "      <Directory Id=\"INSTALLFOLDER\" Name=\"{name}\">"
    );
    out.push_str("        <Component Id=\"MainExecutable\" Guid=\"*\">\n");
    let _ = writeln!(
        out,
        "          <File Id=\"MainExecutableFile\" Source=\"{}\" KeyPath=\"yes\" />",
        xml_escape(binary_source)
    );
    out.push_str("        </Component>\n");
    let mut association_components = Vec::new();
    for (association_index, association) in meta.associations.iter().enumerate() {
        for (extension_index, extension) in association.extensions.iter().enumerate() {
            let component_id = format!("FileAssociation{association_index}_{extension_index}");
            let extension_escaped = xml_escape(extension);
            let prog_id_raw = format!("{}.{}", meta.identifier, extension);
            let prog_id = xml_escape(&prog_id_raw);
            let key_escaped = xml_escape(&format!("{prog_id_raw}\\shell\\open\\command"));
            let open_command =
                xml_escape(&format!("\"[INSTALLFOLDER]{}.exe\" \"%1\"", meta.binary));
            let _ = writeln!(out, "        <Component Id=\"{component_id}\" Guid=\"*\">");
            let _ = writeln!(
                out,
                "          <RegistryKey Root=\"HKCR\" Key=\".{extension_escaped}\">"
            );
            let _ = writeln!(
                out,
                "            <RegistryValue Type=\"string\" Value=\"{prog_id}\" />"
            );
            out.push_str("          </RegistryKey>\n");
            let _ = writeln!(
                out,
                "          <RegistryKey Root=\"HKCR\" Key=\"{key_escaped}\">"
            );
            let _ = writeln!(
                out,
                "            <RegistryValue Type=\"string\" Value=\"{open_command}\" />"
            );
            out.push_str("          </RegistryKey>\n");
            out.push_str("        </Component>\n");
            association_components.push(component_id);
        }
    }
    out.push_str("      </Directory>\n");
    out.push_str("    </StandardDirectory>\n");
    out.push_str("    <StandardDirectory Id=\"ProgramMenuFolder\">\n");
    let _ = writeln!(
        out,
        "      <Directory Id=\"ProgramMenuDir\" Name=\"{name}\">"
    );
    out.push_str("        <Component Id=\"StartMenuShortcut\" Guid=\"*\">\n");
    let shortcut_icon = if icon_source.is_some() {
        " Icon=\"AppIcon.ico\""
    } else {
        ""
    };
    let _ = writeln!(
        out,
        "          <Shortcut Id=\"StartMenuShortcutLink\" Name=\"{name}\" Target=\"[INSTALLFOLDER]{binary}.exe\" WorkingDirectory=\"INSTALLFOLDER\"{shortcut_icon} />"
    );
    out.push_str("          <RemoveFolder Id=\"RemoveProgramMenuDir\" On=\"uninstall\" />\n");
    let registry_key = xml_escape(&format!("Software\\{}", meta.identifier));
    let _ = writeln!(
        out,
        "          <RegistryValue Root=\"HKCU\" Key=\"{registry_key}\" Name=\"StartMenuShortcut\" Type=\"integer\" Value=\"1\" KeyPath=\"yes\" />"
    );
    out.push_str("        </Component>\n");
    out.push_str("      </Directory>\n");
    out.push_str("    </StandardDirectory>\n");
    let _ = writeln!(
        out,
        "    <Feature Id=\"MainFeature\" Title=\"{name}\" Level=\"1\">"
    );
    out.push_str("      <ComponentRef Id=\"MainExecutable\" />\n");
    for component in &association_components {
        let _ = writeln!(out, "      <ComponentRef Id=\"{component}\" />");
    }
    out.push_str("      <ComponentRef Id=\"StartMenuShortcut\" />\n");
    out.push_str("    </Feature>\n");
    out.push_str("  </Package>\n");
    out.push_str("</Wix>\n");
    out
}

/// Renders the AppRun launcher script for an AppImage.
pub(super) fn render_app_run(binary: &str) -> String {
    format!(
        "#!/bin/sh\nset -eu\nHERE=$(CDPATH= cd -- \"$(dirname -- \"$0\")\" && pwd)\nexec \"$HERE/usr/bin/{binary}\" \"$@\"\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundle::config::Association;

    fn sample_meta() -> AppMetadata {
        AppMetadata {
            name: "Hello & <Friends>".to_string(),
            identifier: "dev.rustui.hello".to_string(),
            version: "1.2.3".to_string(),
            binary: "hello".to_string(),
            description: "Say \"hi\" & <go>".to_string(),
            category: "Utility".to_string(),
            copyright: Some("Copyright \u{00a9} 2026 A & B <devs>".to_string()),
            publisher: Some("Rust UI & <Devs>".to_string()),
            homepage: Some("https://example.com/?a=1&b=2".to_string()),
            license: "MIT OR Apache-2.0".to_string(),
            associations: vec![Association {
                extensions: vec!["rui".to_string(), "ruix".to_string()],
                mime: Some("application/x-rust-ui".to_string()),
                description: Some("Rust UI & <Doc>".to_string()),
            }],
        }
    }

    fn plain_meta() -> AppMetadata {
        AppMetadata {
            name: "Hello".to_string(),
            identifier: "dev.rustui.hello".to_string(),
            version: "1.2.3".to_string(),
            binary: "hello".to_string(),
            description: "Hello app".to_string(),
            category: "Utility".to_string(),
            copyright: Some("Copyright 2026 rust-ui".to_string()),
            publisher: None,
            homepage: Some("https://example.com".to_string()),
            license: "MIT OR Apache-2.0".to_string(),
            associations: Vec::new(),
        }
    }

    #[test]
    fn info_plist_golden_escapes_all_fields() {
        let rendered = render_info_plist(&sample_meta(), Some("icon.icns"));
        let expected = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>Hello &amp; &lt;Friends&gt;</string>
  <key>CFBundleExecutable</key>
  <string>hello</string>
  <key>CFBundleIdentifier</key>
  <string>dev.rustui.hello</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>Hello &amp; &lt;Friends&gt;</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>1.2.3</string>
  <key>CFBundleIconFile</key>
  <string>icon.icns</string>
  <key>CFBundleVersion</key>
  <string>1.2.3</string>
  <key>LSMinimumSystemVersion</key>
  <string>11.0</string>
  <key>NSHumanReadableCopyright</key>
  <string>Copyright © 2026 A &amp; B &lt;devs&gt;</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key>
      <string>Rust UI &amp; &lt;Doc&gt;</string>
      <key>CFBundleTypeRole</key>
      <string>Editor</string>
      <key>LSHandlerRank</key>
      <string>Owner</string>
      <key>CFBundleTypeExtensions</key>
      <array>
        <string>rui</string>
        <string>ruix</string>
      </array>
    </dict>
  </array>
</dict>
</plist>
"#;
        assert_eq!(rendered, expected);
    }

    #[test]
    fn desktop_entry_golden_escapes_and_lists_mime_types() {
        let rendered = render_desktop_entry(&sample_meta());
        let expected = "[Desktop Entry]\nType=Application\nName=Hello & <Friends>\nComment=Say \"hi\" & <go>\nExec=hello %F\nIcon=dev.rustui.hello\nTerminal=false\nCategories=Utility;\nMimeType=application/x-rust-ui;\nStartupNotify=true\n";
        assert_eq!(rendered, expected);

        let mut hostile = plain_meta();
        hostile.name = "Evi\nl\\Name\tX".to_string();
        hostile.description = "line1\r\nline2".to_string();
        let rendered = render_desktop_entry(&hostile);
        assert!(rendered.contains("Name=Evi\\nl\\\\Name\\tX\n"));
        assert!(rendered.contains("Comment=line1\\r\\nline2\n"));
        assert!(!rendered.contains("\nName=../../evil"));
    }

    #[test]
    fn appstream_golden_escapes_xml() {
        let rendered = render_appstream(&sample_meta());
        let expected = r#"<?xml version="1.0" encoding="UTF-8"?>
<component type="desktop-application">
  <id>dev.rustui.hello</id>
  <name>Hello &amp; &lt;Friends&gt;</name>
  <summary>Say &quot;hi&quot; &amp; &lt;go&gt;</summary>
  <metadata_license>CC0-1.0</metadata_license>
  <project_license>MIT OR Apache-2.0</project_license>
  <description>
    <p>Say &quot;hi&quot; &amp; &lt;go&gt;</p>
  </description>
  <launchable type="desktop-id">dev.rustui.hello.desktop</launchable>
  <developer_name>Rust UI &amp; &lt;Devs&gt;</developer_name>
  <url type="homepage">https://example.com/?a=1&amp;b=2</url>
  <provides>
    <mediatype>application/x-rust-ui</mediatype>
  </provides>
</component>
"#;
        assert_eq!(rendered, expected);
    }

    #[test]
    fn flatpak_manifest_golden() {
        let icon = FlatpakIconSpec {
            file_name: "icon.png",
            hicolor_dir: "256x256",
            extension: "png",
        };
        let rendered = render_flatpak_manifest(&sample_meta(), Some(&icon));
        let expected = "{\"app-id\":\"dev.rustui.hello\",\"runtime\":\"org.freedesktop.Platform\",\"runtime-version\":\"24.08\",\"sdk\":\"org.freedesktop.Sdk\",\"command\":\"hello\",\"finish-args\":[\"--share=ipc\",\"--socket=fallback-x11\",\"--socket=wayland\",\"--device=dri\"],\"modules\":[{\"name\":\"hello\",\"buildsystem\":\"simple\",\"build-commands\":[\"install -Dm755 hello /app/bin/hello\",\"install -Dm644 dev.rustui.hello.desktop /app/share/applications/dev.rustui.hello.desktop\",\"install -Dm644 dev.rustui.hello.metainfo.xml /app/share/metainfo/dev.rustui.hello.metainfo.xml\",\"install -Dm644 icon.png /app/share/icons/hicolor/256x256/apps/dev.rustui.hello.png\"],\"sources\":[{\"type\":\"file\",\"path\":\"hello\"},{\"type\":\"file\",\"path\":\"dev.rustui.hello.desktop\"},{\"type\":\"file\",\"path\":\"dev.rustui.hello.metainfo.xml\"},{\"type\":\"file\",\"path\":\"icon.png\"}]}]}\n";
        assert_eq!(rendered, expected);

        let parsed = Json::parse(rendered.trim()).expect("valid json");
        assert_eq!(
            parsed.get("app-id").and_then(Json::as_str),
            Some("dev.rustui.hello")
        );

        let rendered = render_flatpak_manifest(&sample_meta(), None);
        assert!(!rendered.contains("icons/hicolor"));
        assert!(!rendered.contains("icon.png"));
        let parsed = Json::parse(rendered.trim()).expect("valid json without icon");
        let module = &parsed
            .get("modules")
            .and_then(Json::as_array)
            .expect("modules")[0];
        assert_eq!(
            module
                .get("sources")
                .and_then(Json::as_array)
                .map(<[Json]>::len),
            Some(3)
        );
    }

    #[test]
    fn wix_source_golden_escapes_and_keeps_stable_upgrade_code() {
        let rendered = render_wix_source(&plain_meta(), "hello.exe", None, "x64");
        let expected = r#"<?xml version="1.0" encoding="UTF-8"?>
<Wix xmlns="http://wixtoolset.org/schemas/v4/wxs">
  <Package Name="Hello" Manufacturer="Hello" Version="1.2.3" UpgradeCode="{4DE8C7CF-E666-4548-A54A-A070035F7211}" Language="1033" Scope="perMachine">
    <MajorUpgrade DowngradeErrorMessage="A newer version of Hello is already installed." />
    <MediaTemplate EmbedCab="yes" />
    <StandardDirectory Id="ProgramFiles64Folder">
      <Directory Id="INSTALLFOLDER" Name="Hello">
        <Component Id="MainExecutable" Guid="*">
          <File Id="MainExecutableFile" Source="hello.exe" KeyPath="yes" />
        </Component>
      </Directory>
    </StandardDirectory>
    <StandardDirectory Id="ProgramMenuFolder">
      <Directory Id="ProgramMenuDir" Name="Hello">
        <Component Id="StartMenuShortcut" Guid="*">
          <Shortcut Id="StartMenuShortcutLink" Name="Hello" Target="[INSTALLFOLDER]hello.exe" WorkingDirectory="INSTALLFOLDER" />
          <RemoveFolder Id="RemoveProgramMenuDir" On="uninstall" />
          <RegistryValue Root="HKCU" Key="Software\dev.rustui.hello" Name="StartMenuShortcut" Type="integer" Value="1" KeyPath="yes" />
        </Component>
      </Directory>
    </StandardDirectory>
    <Feature Id="MainFeature" Title="Hello" Level="1">
      <ComponentRef Id="MainExecutable" />
      <ComponentRef Id="StartMenuShortcut" />
    </Feature>
  </Package>
</Wix>
"#;
        assert_eq!(rendered, expected);

        let escaped = render_wix_source(
            &sample_meta(),
            "C:\\A&B\\hello.exe",
            Some("icon&.ico"),
            "x64",
        );
        assert!(escaped.contains("Name=\"Hello &amp; &lt;Friends&gt;\""));
        assert!(escaped.contains("Manufacturer=\"Rust UI &amp; &lt;Devs&gt;\""));
        assert!(!escaped.contains("Manufacturer=\"Copyright"));
        assert!(escaped.contains("<RemoveFolder Id=\"RemoveProgramMenuDir\" On=\"uninstall\" />"));
        assert!(escaped.contains("Source=\"C:\\A&amp;B\\hello.exe\""));
        assert!(escaped.contains("SourceFile=\"icon&amp;.ico\""));
        assert!(escaped.contains("Value=\"&quot;[INSTALLFOLDER]hello.exe&quot; &quot;%1&quot;\""));
        assert!(escaped.contains("Key=\"Software\\dev.rustui.hello\""));
        assert!(escaped.contains("Key=\".rui\""));
    }

    #[test]
    fn wix_source_uses_the_program_files_folder_of_the_architecture() {
        let x86 = render_wix_source(&plain_meta(), "hello.exe", None, "x86");
        assert!(x86.contains("<StandardDirectory Id=\"ProgramFilesFolder\">"));
        assert!(!x86.contains("ProgramFiles64Folder"));
        for arch in ["x64", "arm64"] {
            let rendered = render_wix_source(&plain_meta(), "hello.exe", None, arch);
            assert!(
                rendered.contains("<StandardDirectory Id=\"ProgramFiles64Folder\">"),
                "{arch}"
            );
            assert!(
                !rendered.contains("<StandardDirectory Id=\"ProgramFilesFolder\">"),
                "{arch}"
            );
        }
    }

    #[test]
    fn hostile_strings_never_break_out_of_xml_or_desktop_values() {
        let mut meta = plain_meta();
        meta.name = "</string><script>alert(1)</script>".to_string();
        meta.copyright = Some("]]><evil/>".to_string());
        meta.publisher = Some("]]><evil/>".to_string());
        meta.associations.push(Association {
            extensions: vec!["rui".to_string()],
            mime: None,
            description: Some("</string><inject/>".to_string()),
        });
        let plist = render_info_plist(&meta, Some("icon.icns"));
        assert!(!plist.contains("<script>"));
        assert!(!plist.contains("<evil/>"));
        assert!(!plist.contains("<inject/>"));
        assert!(plist.contains("&lt;/string&gt;&lt;script&gt;"));
        let appstream = render_appstream(&meta);
        assert!(!appstream.contains("<evil/>"));
        assert!(appstream.contains("]]&gt;&lt;evil/&gt;"));
        let wix = render_wix_source(&meta, "hello.exe", None, "x64");
        assert!(!wix.contains("<script>"));
        assert!(wix.contains("&lt;/string&gt;&lt;script&gt;"));
        let desktop = render_desktop_entry(&meta);
        assert!(desktop.contains("Name=</string><script>alert(1)</script>"));
        assert!(!desktop.contains("</script>\nExec="));
    }

    #[test]
    fn app_run_script_executes_installed_binary() {
        assert_eq!(
            render_app_run("hello"),
            "#!/bin/sh\nset -eu\nHERE=$(CDPATH= cd -- \"$(dirname -- \"$0\")\" && pwd)\nexec \"$HERE/usr/bin/hello\" \"$@\"\n"
        );
    }
}
