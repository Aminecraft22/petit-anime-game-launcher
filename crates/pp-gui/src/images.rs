//! Decodifica delle immagini (anche webp) fuori dal thread della GUI.

use std::path::Path;

use pp_core::visuals::Visuals;
use relm4::gtk::prelude::Cast;
use relm4::gtk::{gdk, glib};

/// Immagine RGBA già decodificata, pronta per diventare una texture.
#[derive(Debug, Clone)]
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Le immagini ufficiali decodificate, più i percorsi da cui vengono.
#[derive(Debug, Clone, Default)]
pub struct Decoded {
    pub paths: Visuals,
    pub background: Option<Rgba>,
    pub theme: Option<Rgba>,
    pub logo: Option<Rgba>,
}

pub fn load(path: &Path, max_width: u32) -> Option<Rgba> {
    let img = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok()?;
    let img = if img.width() > max_width {
        img.resize(max_width, u32::MAX, image::imageops::FilterType::Lanczos3)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    Some(Rgba { width: rgba.width(), height: rgba.height(), pixels: rgba.into_raw() })
}

pub fn decode(v: Visuals) -> Decoded {
    Decoded {
        background: v.background.as_deref().and_then(|p| load(p, 1920)),
        theme: v.theme.as_deref().and_then(|p| load(p, 1920)),
        logo: v.logo.as_deref().and_then(|p| load(p, 320)),
        paths: v,
    }
}

pub fn texture_from_rgba(img: Rgba) -> Option<gdk::Texture> {
    if img.width == 0 || img.height == 0 {
        return None;
    }
    let stride = img.width as usize * 4;
    let bytes = glib::Bytes::from_owned(img.pixels);
    Some(
        gdk::MemoryTexture::new(img.width as i32, img.height as i32, gdk::MemoryFormat::R8g8b8a8, &bytes, stride)
            .upcast(),
    )
}

pub fn texture_from_path(path: &Path) -> Option<gdk::Texture> {
    load(path, 2560).and_then(texture_from_rgba)
}
