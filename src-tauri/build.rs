use std::fs;
use std::path::Path;

fn ensure_icon() {
    let icon_path = Path::new("icons/icon.ico");
    if !icon_path.exists() {
        if let Some(parent) = icon_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let w: u32 = 16;
        let h: u32 = 16;
        let img_data_len = 40 + (w * h * 4) + (w * 4);
        let mut ico = Vec::new();
        // ICONDIR
        ico.extend_from_slice(&0u16.to_le_bytes());
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&1u16.to_le_bytes());
        // ICONDIRENTRY
        ico.push(w as u8);
        ico.push(h as u8);
        ico.push(0);
        ico.push(0);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&img_data_len.to_le_bytes());
        ico.extend_from_slice(&22u32.to_le_bytes());
        // BITMAPINFOHEADER
        ico.extend_from_slice(&40u32.to_le_bytes());
        ico.extend_from_slice(&(w as i32).to_le_bytes());
        ico.extend_from_slice(&((h * 2) as i32).to_le_bytes());
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&0u32.to_le_bytes());
        ico.extend_from_slice(&(img_data_len - 40).to_le_bytes());
        ico.extend_from_slice(&0u32.to_le_bytes());
        ico.extend_from_slice(&0u32.to_le_bytes());
        ico.extend_from_slice(&0u32.to_le_bytes());
        ico.extend_from_slice(&0u32.to_le_bytes());
        // Pixel Data
        ico.resize(ico.len() + (w * h * 4) as usize, 0xEE);
        // Mask
        ico.resize(ico.len() + (w * 4) as usize, 0);
        let _ = fs::write(icon_path, ico);
    }
}

fn main() {
    ensure_icon();
    tauri_build::build();
}
