// Génère l'icône .ico à partir du même code de dessin que l'icône de la barre des tâches,
// puis l'embarque dans l'exécutable (Explorateur, Gestionnaire des tâches, démarrage).
#[allow(dead_code)]
#[path = "src/icon.rs"]
mod icon;

fn main() {
    println!("cargo:rerun-if-changed=src/icon.rs");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let sizes = [16u32, 24, 32, 48, 64, 256];
    let pngs: Vec<Vec<u8>> = sizes.iter().map(|&s| icon::png(s, &icon::render(s, icon::Look::Connected))).collect();
    let mut ico = vec![0, 0, 1, 0];
    ico.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (s, p) in sizes.iter().zip(&pngs) {
        let d = if *s >= 256 { 0 } else { *s as u8 };
        ico.extend_from_slice(&[d, d, 0, 0, 1, 0, 32, 0]);
        ico.extend_from_slice(&(p.len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += p.len() as u32;
    }
    for p in &pngs {
        ico.extend_from_slice(p);
    }
    let ico_path = out.join("app.ico");
    std::fs::write(&ico_path, ico).unwrap();

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon(ico_path.to_str().unwrap())
            .set("FileDescription", "Gotify Lite")
            .set("ProductName", "Gotify Lite")
            .set("LegalCopyright", "MIT");
        res.compile().unwrap();
    }
}
