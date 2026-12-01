//! Icônes dessinées en code (aucun fichier à embarquer) + encodeur PNG minimal.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    Connected,
    Disconnected,
    Muted,
}

impl Look {
    fn bg(self) -> [f32; 3] {
        match self {
            Look::Connected => [0.17, 0.42, 0.69],   // bleu
            Look::Disconnected => [0.45, 0.47, 0.50], // gris
            Look::Muted => [0.80, 0.45, 0.10],        // orange
        }
    }
}

fn rounded_rect(x: f32, y: f32, r: f32) -> bool {
    let dx = (x - 0.5).abs() - (0.5 - r);
    let dy = (y - 0.5).abs() - (0.5 - r);
    let (ox, oy) = (dx.max(0.0), dy.max(0.0));
    (ox * ox + oy * oy).sqrt() <= r && dx.max(dy) <= r
}

fn circle(x: f32, y: f32, cx: f32, cy: f32, r: f32) -> bool {
    (x - cx).powi(2) + (y - cy).powi(2) <= r * r
}

fn bell(x: f32, y: f32) -> bool {
    let cx = 0.5;
    let dome = y <= 0.47 && circle(x, y, cx, 0.47, 0.21);
    let body = (0.47..=0.68).contains(&y) && (x - cx).abs() <= 0.21 + (y - 0.47) * 0.35;
    let rim = (0.66..=0.72).contains(&y) && (x - cx).abs() <= 0.30;
    let knob = circle(x, y, cx, 0.25, 0.05);
    let clapper = circle(x, y, cx, 0.78, 0.065);
    dome || body || rim || knob || clapper
}

fn slash(x: f32, y: f32, w: f32) -> bool {
    // segment (0.22,0.20) -> (0.80,0.80)
    let (ax, ay, bx, by) = (0.22, 0.20, 0.80, 0.80);
    let (vx, vy) = (bx - ax, by - ay);
    let t = (((x - ax) * vx + (y - ay) * vy) / (vx * vx + vy * vy)).clamp(0.0, 1.0);
    let (px, py) = (ax + t * vx - x, ay + t * vy - y);
    (px * px + py * py).sqrt() <= w
}

/// RGBA `size`×`size`, anti-aliasé par sur-échantillonnage 4×4.
pub fn render(size: u32, look: Look) -> Vec<u8> {
    let bg = look.bg();
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    const SS: u32 = 4;
    for py in 0..size {
        for px in 0..size {
            let (mut a, mut r, mut g, mut b) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let x = (px as f32 + (sx as f32 + 0.5) / SS as f32) / size as f32;
                    let y = (py as f32 + (sy as f32 + 0.5) / SS as f32) / size as f32;
                    if !rounded_rect(x, y, 0.24) {
                        continue;
                    }
                    let mut c = bg;
                    if bell(x, y) {
                        c = [1.0, 1.0, 1.0];
                    }
                    if look == Look::Muted {
                        if slash(x, y, 0.075) {
                            c = bg;
                        }
                        if slash(x, y, 0.04) {
                            c = [1.0, 1.0, 1.0];
                        }
                    }
                    a += 1.0;
                    r += c[0];
                    g += c[1];
                    b += c[2];
                }
            }
            let n = (SS * SS) as f32;
            if a > 0.0 {
                out.extend_from_slice(&[(r / a * 255.0) as u8, (g / a * 255.0) as u8, (b / a * 255.0) as u8, (a / n * 255.0) as u8]);
            } else {
                out.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

/// PNG RGBA non compressé (blocs deflate « stored ») : suffisant pour une icône de 64 px.
pub fn png(size: u32, rgba: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(rgba.len() + size as usize);
    for row in rgba.chunks(size as usize * 4) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let chunks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, ch) in chunks.iter().enumerate() {
        z.push((i == chunks.len() - 1) as u8);
        z.extend_from_slice(&(ch.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(ch.len() as u16)).to_le_bytes());
        z.extend_from_slice(ch);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());

    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut chunk = |ty: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut c = ty.to_vec();
        c.extend_from_slice(data);
        out.extend_from_slice(&c);
        out.extend_from_slice(&crc32(&c).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&size.to_be_bytes());
    ihdr.extend_from_slice(&size.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn crc() {
        assert_eq!(super::crc32(b"123456789"), 0xCBF4_3926);
    }
}
