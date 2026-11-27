//! BGRA -> JPEG。

use jpeg_encoder::{ColorType, Encoder};

/// 把一帧 BGRA（top-down，紧密排列，无行填充）编成 JPEG。
pub fn encode_bgra(bgra: &[u8], width: u16, height: u16, quality: u8) -> Result<Vec<u8>, String> {
    let need = width as usize * height as usize * 4;
    if bgra.len() < need {
        return Err(format!(
            "帧数据不足: 期望 {need} 字节，实际 {}",
            bgra.len()
        ));
    }
    let mut out: Vec<u8> = Vec::with_capacity(need / 8 + 1024);
    Encoder::new(&mut out, quality)
        .encode(&bgra[..need], width, height, ColorType::Bgra)
        .map_err(|e| format!("JPEG 编码失败: {e:?}"))?;
    Ok(out)
}
