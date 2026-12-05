//! Saves a game's icon (taken from its .exe) as a PNG, so the library can show it.

use std::path::Path;

use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP, HGDIOBJ,
};
use windows::Win32::UI::Shell::SHDefExtractIconW;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

use crate::winutil;

const SIZE: u32 = 64;

/// Writes `<data>/icons/<game>.png` from the exe's icon, once per game.
pub fn ensure_game_icon(game_folder: &str, exe: Option<&str>) {
    let Some(exe) = exe else { return };
    let out = clipper_common::paths::game_icon(game_folder);
    if out.exists() {
        return;
    }
    match save_exe_icon(exe, &out) {
        Ok(()) => log::info!("saved icon for {game_folder}"),
        Err(e) => log::warn!("no icon for {game_folder} ({exe}): {e}"),
    }
}

fn save_exe_icon(exe: &str, out: &Path) -> anyhow::Result<()> {
    let rgba = unsafe { extract_rgba(exe)? };
    std::fs::create_dir_all(out.parent().unwrap())?;
    let tmp = out.with_extension("png.tmp");
    {
        let file = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
        let mut enc = png::Encoder::new(file, rgba.0, rgba.1);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()?.write_image_data(&rgba.2)?;
    }
    std::fs::rename(&tmp, out)?;
    Ok(())
}

/// Returns (width, height, RGBA pixels) of the exe's main icon.
unsafe fn extract_rgba(exe: &str) -> anyhow::Result<(u32, u32, Vec<u8>)> {
    let path = winutil::wide(exe);
    let mut icon = HICON::default();
    let hr = SHDefExtractIconW(PCWSTR(path.as_ptr()), 0, 0, Some(&mut icon), None, SIZE);
    if hr.is_err() || hr.0 == 1 || icon.is_invalid() {
        anyhow::bail!("exe has no icon");
    }
    let result = icon_to_rgba(icon);
    let _ = DestroyIcon(icon);
    result
}

unsafe fn icon_to_rgba(icon: HICON) -> anyhow::Result<(u32, u32, Vec<u8>)> {
    let mut info = ICONINFO::default();
    GetIconInfo(icon, &mut info)?;
    let free = |b: HBITMAP| {
        if !b.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(b.0));
        }
    };
    let result = (|| {
        if info.hbmColor.is_invalid() {
            anyhow::bail!("monochrome icon");
        }
        let mut bm = BITMAP::default();
        GetObjectW(HGDIOBJ(info.hbmColor.0), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _));
        let (w, h) = (bm.bmWidth.max(1) as u32, bm.bmHeight.max(1) as u32);
        let color = read_bits(info.hbmColor, w, h)?;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        let mut any_alpha = false;
        for (i, px) in color.chunks_exact(4).enumerate() {
            rgba[i * 4] = px[2];
            rgba[i * 4 + 1] = px[1];
            rgba[i * 4 + 2] = px[0];
            rgba[i * 4 + 3] = px[3];
            any_alpha |= px[3] != 0;
        }
        // Old-style icons have no alpha channel: use the mask for transparency.
        if !any_alpha {
            let mask = read_bits(info.hbmMask, w, h).unwrap_or_default();
            for i in 0..(w * h) as usize {
                let transparent = mask.get(i * 4).is_some_and(|m| *m != 0);
                rgba[i * 4 + 3] = if transparent { 0 } else { 255 };
            }
        }
        Ok((w, h, rgba))
    })();
    free(info.hbmColor);
    free(info.hbmMask);
    result
}

/// Reads a bitmap as top-down 32-bit BGRA.
unsafe fn read_bits(bmp: HBITMAP, w: u32, h: u32) -> anyhow::Result<Vec<u8>> {
    let dc = CreateCompatibleDC(None);
    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut buf = vec![0u8; (w * h * 4) as usize];
    let lines = GetDIBits(dc, bmp, 0, h, Some(buf.as_mut_ptr() as *mut _), &mut bmi, DIB_RGB_COLORS);
    let _ = DeleteDC(dc);
    if lines == 0 {
        anyhow::bail!("could not read icon pixels");
    }
    Ok(buf)
}

#[cfg(test)]
mod tests {
    #[test]
    fn extracts_notepad_icon() {
        let (w, h, px) = unsafe { super::extract_rgba(r"C:\Windows\System32\notepad.exe").unwrap() };
        assert!(w >= 32 && h >= 32);
        assert!(px.chunks_exact(4).any(|p| p[3] > 0), "icon is fully transparent");
    }
}
