//! 存储快照仅携带主题资产清单。启用后由主窗口按需一次性读取当前主题。

use super::archive::{sha256_hex, validate_entry_path, MAX_ENTRY_BYTES};
use super::manifest::{unsupported_required_capabilities, valid_plugin_id};
use super::permissions::{effective_grant, has_missing_required, valid_profile};
use super::registry::{package_dir, InstalledRecord, Registry};
use super::ExtensionStore;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use image::{ImageFormat, ImageReader};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Cursor, Read};

const MAX_ASSET_BYTES: usize = 3 * 1024 * 1024;
const MAX_ICONS: usize = 64;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeAssets {
    #[serde(skip_serializing_if = "Option::is_none")]
    font: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    background: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    texture: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    icons: BTreeMap<String, String>,
}

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Font,
    Background,
    Texture,
    Icon,
}

impl Kind {
    fn limit(self) -> usize {
        match self {
            Self::Background => MAX_ENTRY_BYTES,
            Self::Font => 1024 * 1024,
            Self::Texture => 512 * 1024,
            Self::Icon => 128 * 1024,
        }
    }

    fn matches_path(self, path: &str) -> bool {
        match (self, extension(path).as_str()) {
            (Self::Font, "woff2") => true,
            (Self::Font, _) => false,
            (_, "png" | "webp") => true,
            (Self::Background | Self::Texture, "jpg" | "jpeg") => true,
            _ => false,
        }
    }

    fn validate(self, path: &str, bytes: &[u8]) -> bool {
        let max_side = match self {
            Self::Font => return valid_woff2(bytes),
            Self::Background => 4096,
            Self::Texture => 1024,
            Self::Icon => 512,
        };
        let Ok(reader) = ImageReader::new(Cursor::new(bytes)).with_guessed_format() else {
            return false;
        };
        let expected = match extension(path).as_str() {
            "png" => ImageFormat::Png,
            "jpg" | "jpeg" => ImageFormat::Jpeg,
            "webp" => ImageFormat::WebP,
            _ => return false,
        };
        reader.format() == Some(expected)
            && reader.into_dimensions().is_ok_and(|(width, height)| {
                (1..=max_side).contains(&width) && (1..=max_side).contains(&height)
            })
    }
}

fn extension(path: &str) -> String {
    path.rsplit_once('.')
        .map_or_else(String::new, |(_, suffix)| suffix.to_ascii_lowercase())
}

// 字体轮廓由 WebView 的字体加载器解析。这里约束容器长度及解压后的 SFNT 上限。
fn valid_woff2(data: &[u8]) -> bool {
    if data.len() <= 48 || !data.starts_with(b"wOF2") {
        return false;
    }
    let u32_at = |i| u32::from_be_bytes(data[i..i + 4].try_into().unwrap());
    let tables = u16::from_be_bytes([data[12], data[13]]);
    u32_at(8) as usize == data.len()
        && tables > 0
        && (1..=8 * 1024 * 1024).contains(&u32_at(16))
        && (1..=data.len() - 48).contains(&(u32_at(20) as usize))
}

impl ThemeAssets {
    // 多个槽共用同一张图时按最严格的限制校验，计量、读取和编码各一次。
    pub(super) fn entries(&self) -> Result<BTreeMap<&str, Kind>, String> {
        if self.icons.len() > MAX_ICONS
            || self.icons.keys().any(|name| {
                !(1..=48).contains(&name.len())
                    || !name.as_bytes()[0].is_ascii_lowercase()
                    || !name
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            })
        {
            return Err("INVALID_MANIFEST: 图标名称非法或数量超过 64 个".into());
        }
        let mut entries = BTreeMap::new();
        let paths = self
            .font
            .iter()
            .map(|p| (p, Kind::Font))
            .chain(self.background.iter().map(|p| (p, Kind::Background)))
            .chain(self.texture.iter().map(|p| (p, Kind::Texture)))
            .chain(self.icons.values().map(|p| (p, Kind::Icon)));
        for (path, kind) in paths {
            if !path.starts_with("assets/")
                || validate_entry_path(path)? != *path
                || !kind.matches_path(path)
            {
                return Err(format!("INVALID_MANIFEST: 主题资源路径或格式非法 ({path})"));
            }
            entries.insert(path.as_str(), kind);
        }
        Ok(entries)
    }

    pub(super) fn validate_files(
        &self,
        files: &BTreeMap<String, Vec<u8>>,
    ) -> Result<BTreeMap<String, String>, String> {
        let mut remaining = MAX_ASSET_BYTES;
        let mut hashes = BTreeMap::new();
        for (path, kind) in self.entries()? {
            let bytes = files
                .get(path)
                .ok_or_else(|| format!("INVALID_MANIFEST: 缺少主题资源 ({path})"))?;
            if bytes.len() > kind.limit().min(remaining) || !kind.validate(path, bytes) {
                return Err(format!(
                    "INVALID_MANIFEST: 主题资源格式、尺寸或大小非法 ({path})"
                ));
            }
            remaining -= bytes.len();
            hashes.insert(path.to_owned(), sha256_hex(bytes));
        }
        Ok(hashes)
    }
}

fn selected_theme<'a>(
    reg: &'a Registry,
    id: &str,
    profile: &str,
) -> Result<&'a InstalledRecord, String> {
    let (platform, target, selections) = if cfg!(target_os = "android") {
        ("mobile", "android", &reg.selections.mobile)
    } else {
        ("desktop", "windows", &reg.selections.desktop)
    };
    let record = reg.packages.get(id).ok_or("PLUGIN_NOT_FOUND")?;
    let manifest = &record.manifest;
    if reg.safe_mode
        || reg.quarantined.contains(id)
        || !record.enabled
        || record.pending_permission_review
        || selections.get("theme.tokens").map(String::as_str) != Some(id)
        || !manifest.targets.iter().any(|t| t == target)
        || !manifest.contributes.iter().any(|c| {
            c.slot == "theme.tokens"
                && c.scope.as_deref().unwrap_or("global") == "global"
                && c.platform.as_deref().is_none_or(|p| p == platform)
        })
        || !unsupported_required_capabilities(manifest).is_empty()
    {
        return Err("PLUGIN_DENIED: 当前平台未启用该全局主题".into());
    }
    let grant = effective_grant(
        manifest,
        reg.permissions.get(profile).and_then(|m| m.get(id)),
    );
    if !grant.granted.contains("ui.contribute") || has_missing_required(manifest, &grant) {
        return Err("PLUGIN_DENIED: 当前档案缺少主题授权".into());
    }
    Ok(record)
}

impl ExtensionStore {
    pub(super) fn read_theme_assets(
        &self,
        id: &str,
        profile: &str,
    ) -> Result<BTreeMap<String, String>, String> {
        if !valid_profile(profile) || !valid_plugin_id(id) {
            return Err("INVALID_ARGUMENT: 档案或插件标识非法".into());
        }
        let _files = self.package_files.read().unwrap_or_else(|e| e.into_inner());
        let registry = self.snapshot_registry();
        let record = selected_theme(&registry, id, profile)?;
        let Some(assets) = &record.manifest.assets else {
            return Ok(BTreeMap::new());
        };
        if semver::Version::parse(&record.version).is_err() {
            return Err("INVALID_MANIFEST: 主题版本非法".into());
        }
        let root = self.root.canonicalize().map_err(|e| e.to_string())?;
        let dir = package_dir(&root, id, &record.version);
        let mut remaining = MAX_ASSET_BYTES;
        let mut output = BTreeMap::new();
        for (path, kind) in assets.entries()? {
            let expected = record
                .asset_hashes
                .get(path)
                .ok_or("INVALID_MANIFEST: 资源缺少摘要")?;
            let file = dir.join(path).canonicalize().map_err(|e| e.to_string())?;
            if !file.starts_with(dir.join("assets")) || !file.is_file() {
                return Err("INVALID_MANIFEST: 主题资源路径越界".into());
            }
            let limit = remaining.min(kind.limit());
            let mut data = Vec::new();
            File::open(file)
                .and_then(|file| file.take((limit + 1) as u64).read_to_end(&mut data))
                .map_err(|e| e.to_string())?;
            if data.len() > limit || sha256_hex(&data) != *expected {
                return Err(format!(
                    "INVALID_MANIFEST: 主题资源与安装内容不一致 ({path})"
                ));
            }
            remaining -= data.len();
            output.insert(path.to_owned(), STANDARD.encode(data));
        }
        // 文件读锁固定安装版本，权限变更及切换主题可并发提交，交付前检查最新授权。
        selected_theme(&self.snapshot_registry(), id, profile)?;
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extensions::archive::{build_test_zip, unpack_zip};
    use crate::extensions::manifest::validate_archive;
    use serde_json::json;

    const FONT: &[u8] = include_bytes!("../../../src/assets/fonts/Barlow-Regular.woff2");
    const ID: &str = "org.example.assets";

    fn image_bytes(side: u32, format: ImageFormat) -> Vec<u8> {
        let mut output = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(side, 1)
            .write_to(&mut output, format)
            .unwrap();
        output.into_inner()
    }

    fn asset_zip() -> Vec<u8> {
        let manifest = json!({
            "manifestVersion": 1, "id": ID, "name": "资源测试", "version": "1.0.0",
            "sdk": {"min": 1,"max": 1}, "targets": ["windows", "android"],
            "permissions": ["ui.contribute"],
            "contributes": [{"slot":"theme.tokens", "tokens":"theme.json"}],
            "assets": {
                "font": "assets/face.woff2", "background": "assets/photo.jpg",
                "texture": "assets/tile.webp",
                "icons": {"play": "assets/icons/play.png", "next": "assets/icons/play.png"}
            }
        });
        build_test_zip(&[
            (
                "manifest.json",
                &serde_json::to_vec(&manifest).unwrap(),
                0,
                0,
            ),
            ("theme.json", b"{}", 0, 0),
            ("assets/face.woff2", FONT, 0, 0),
            (
                "assets/photo.jpg",
                &image_bytes(12, ImageFormat::Jpeg),
                0,
                0,
            ),
            (
                "assets/tile.webp",
                &image_bytes(24, ImageFormat::WebP),
                0,
                0,
            ),
            (
                "assets/icons/play.png",
                &image_bytes(32, ImageFormat::Png),
                0,
                0,
            ),
            (
                "assets/unused.png",
                &image_bytes(64, ImageFormat::Png),
                0,
                0,
            ),
        ])
    }

    #[test]
    fn asset_validation_rejects_invalid_names_formats_and_limits() {
        for value in [
            json!({"icons":{"x": "assets/icon.svg"}}),
            json!({"icons":{"x": "assets/icon.jpg"}}),
            json!({"icons":{"X": "assets/icon.png"}}),
            json!({"icons":{"": "assets/icon.png"}}),
            json!({"texture": "assets/../photo.jpg"}),
            json!({"background": "https://example.org/image.jpg"}),
            json!({"font": "assets/font.ttf"}),
        ] {
            let assets: ThemeAssets = serde_json::from_value(value).unwrap();
            assert!(assets.entries().is_err());
        }
        let mut archive = unpack_zip(&asset_zip()).unwrap();
        let mut font = FONT.to_vec();
        font[16..20].copy_from_slice(&u32::MAX.to_be_bytes());
        archive.files.insert("assets/face.woff2".to_string(), font);
        assert!(validate_archive(archive).is_err());
        for invalid in [
            b"<svg/>".to_vec(),
            image_bytes(512, ImageFormat::Jpeg),
            image_bytes(513, ImageFormat::Png),
            vec![0; 128 * 1024 + 1],
        ] {
            let mut archive = unpack_zip(&asset_zip()).unwrap();
            archive
                .files
                .insert("assets/icons/play.png".to_string(), invalid);
            assert!(validate_archive(archive).is_err());
        }
        let mut archive = unpack_zip(&asset_zip()).unwrap();
        archive.files.remove("assets/icons/play.png");
        assert!(validate_archive(archive).is_err());
    }

    #[test]
    fn duplicate_assets_count_once_and_obey_strictest_limit() {
        let mut assets = ThemeAssets::default();
        let mut files = BTreeMap::new();
        let mut icon = image_bytes(8, ImageFormat::Png);
        icon.resize(Kind::Icon.limit(), 0);
        for i in 0..24 {
            let name = format!("assets/{i}.png");
            assets.icons.insert(format!("icon{i}"), name.clone());
            files.insert(name, icon.clone());
        }
        assets.background = Some("assets/0.png".to_owned());
        assert_eq!(assets.validate_files(&files).unwrap().len(), 24);
        assets.texture = Some("assets/more.png".to_owned());
        files.insert(
            "assets/more.png".to_owned(),
            image_bytes(1, ImageFormat::Png),
        );
        assert!(assets.validate_files(&files).is_err());
        assets.texture = None;
        files.insert(
            "assets/0.png".to_owned(),
            image_bytes(513, ImageFormat::Png),
        );
        assert!(assets.validate_files(&files).is_err());
        assets.icons = (0..65)
            .map(|i| (format!("icon{i}"), "assets/0.png".to_owned()))
            .collect();
        assert!(assets.entries().is_err());
    }

    #[test]
    fn only_current_authorized_theme_can_read_untampered_files() {
        let root = std::env::temp_dir().join(format!("ypm-theme-{:016x}", rand::random::<u64>()));
        let store = ExtensionStore::open(root.clone());
        let platform = if cfg!(target_os = "android") {
            "mobile"
        } else {
            "desktop"
        };
        let package = asset_zip();
        let permissions = ["ui.contribute".to_owned()];
        let snapshot = store
            .install_bytes(&package, "guest", &permissions, "local")
            .unwrap();
        let meta = serde_json::to_value(&snapshot.packages[0]).unwrap();
        assert_eq!(meta["assets"]["font"], "assets/face.woff2");
        assert!(meta.get("assetHashes").is_none());
        assert!(store.read_theme_assets(ID, "guest").is_err());
        store.set_enabled(ID, true, "guest", None).unwrap();
        assert!(store.read_theme_assets(ID, "guest").is_err());
        store.apply_theme(platform, ID, "guest").unwrap();
        assert!(store.read_theme_assets(ID, "account-12").is_err());
        let result = store.read_theme_assets(ID, "guest").unwrap();
        assert_eq!(result.len(), 4);
        assert_eq!(result["assets/face.woff2"], STANDARD.encode(FONT));
        store.set_safe_mode(true, "guest").unwrap();
        assert!(store.read_theme_assets(ID, "guest").is_err());
        store.set_safe_mode(false, "guest").unwrap();
        let icon = package_dir(&root, ID, "1.0.0").join("assets/icons/play.png");
        std::fs::write(icon, image_bytes(16, ImageFormat::Png)).unwrap();
        assert!(store.read_theme_assets(ID, "guest").is_err());
        store
            .install_bytes(&package, "guest", &permissions, "local")
            .unwrap();
        store.apply_theme(platform, ID, "guest").unwrap();
        assert_eq!(store.read_theme_assets(ID, "guest").unwrap(), result);
        store
            .update_permissions(ID, "guest", &[], &permissions)
            .unwrap();
        assert!(store.read_theme_assets(ID, "guest").is_err());
        drop(store);
        let _ = std::fs::remove_dir_all(root);
    }
}
