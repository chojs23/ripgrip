//! A picture in a cell, as the value panel shows it.

use std::sync::Arc;

use gpui_kit::{
    App, Image, ImageFormat, ObjectFit, RenderImage, Role, SvgRenderer, Task, canvas, checkerboard, component::v_flex,
    div, fill, img, prelude::*,
};
use ripgrip_db::{Value, cell_file};

use crate::{
    action::size_text,
    theme::{dp, palette},
    widgets::small_text,
};

const MAX_BYTES: usize = 16 * 1024 * 1024;
/// Each one takes four bytes of memory.
const MAX_PIXELS: u64 = 40_000_000;
/// Not every graphics card can draw more in one piece.
const MAX_SIDE: u32 = 8192;

/// What the value panel has of a cell.
pub enum Shown {
    Text,
    /// These bytes look like a picture. Whether they are one is about to come out.
    Loading {
        bytes: Arc<Vec<u8>>,
        _work: Task<()>,
    },
    Picture(Arc<Vec<u8>>, Arc<RenderImage>),
    /// These bytes only look like a picture, so their text is there.
    Broken(Arc<Vec<u8>>),
}

impl Shown {
    pub fn bytes(&self) -> Option<&Vec<u8>> {
        match self {
            Self::Text => None,
            Self::Loading { bytes, .. } | Self::Picture(bytes, _) | Self::Broken(bytes) => Some(bytes),
        }
    }

    pub fn is_text(&self) -> bool {
        matches!(self, Self::Text | Self::Broken(_))
    }
}

/// The bytes of a value that looks like a picture, unless it would take too much memory. A database can hold
/// anything.
pub fn bytes_of(value: &Value) -> Option<&Vec<u8>> {
    let Value::Bytes(bytes) = value else { return None };
    let (width, height) = cell_file::picture_size(bytes).filter(|_| bytes.len() <= MAX_BYTES)?;
    let fits = [width, height].iter().all(|side| (1..=MAX_SIDE).contains(side));
    (fits && u64::from(width) * u64::from(height) <= MAX_PIXELS).then_some(bytes)
}

fn format_of(bytes: &[u8]) -> Option<(ImageFormat, &'static str)> {
    match cell_file::extension_of(bytes) {
        "png" => Some((ImageFormat::Png, "PNG")),
        "jpg" => Some((ImageFormat::Jpeg, "JPEG")),
        "gif" => Some((ImageFormat::Gif, "GIF")),
        "webp" => Some((ImageFormat::Webp, "WebP")),
        "bmp" => Some((ImageFormat::Bmp, "BMP")),
        _ => None,
    }
}

pub fn decode(bytes: &[u8], renderer: SvgRenderer) -> Option<Arc<RenderImage>> {
    let (format, _) = format_of(bytes)?;
    Image::from_bytes(format, cell_file::still(bytes)).to_image_data(renderer).ok()
}

pub fn draw(bytes: &[u8], picture: &Arc<RenderImage>, cx: &App) -> impl IntoElement + use<> {
    let (colors, size) = (palette(cx), picture.size(0));
    let kind = format_of(bytes).map_or("", |(_, kind)| kind);
    let about = format!("{kind}   {} × {}   {}", size.width.0, size.height.0, size_text(bytes.len() as u64));
    let (paper, squares) = (colors.surface, checkerboard(colors.border, 8.));
    let ground = canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let place = ObjectFit::ScaleDown.get_bounds(bounds, size);
            window.paint_quad(fill(place, paper));
            window.paint_quad(fill(place, squares));
        },
    );
    let picture = img(picture.clone())
        .id("picture")
        .role(Role::Image)
        .aria_label(kind)
        .size_full()
        .object_fit(ObjectFit::ScaleDown);
    let picture = div().relative().flex_1().min_h_0().child(ground.absolute().size_full()).child(picture);
    v_flex().size_full().gap(dp(6.)).child(picture).child(small_text(about, colors.text_muted))
}
