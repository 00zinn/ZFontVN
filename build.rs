use std::env;
use std::fs::{self, File};
use std::path::PathBuf;

fn render_svg_rgba(tree: &resvg::usvg::Tree, size: u32) -> Vec<u8> {
    let mut pixmap = tiny_skia::Pixmap::new(size, size).expect("failed to allocate pixmap");
    let svg_size = tree.size();
    let sx = size as f32 / svg_size.width();
    let sy = size as f32 / svg_size.height();
    let transform = tiny_skia::Transform::from_scale(sx, sy);
    resvg::render(tree, transform, &mut pixmap.as_mut());

    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for px in pixmap.pixels() {
        let c = px.demultiply();
        rgba.push(c.red());
        rgba.push(c.green());
        rgba.push(c.blue());
        rgba.push(c.alpha());
    }
    rgba
}

#[cfg(target_os = "windows")]
fn embed_windows_icon(ico_path: &std::path::Path) {
    let mut res = winresource::WindowsResource::new();
    res.set_icon(ico_path.to_str().expect("invalid ico path"))
        .set("ProductName", "ZFontVN")
        .set("FileDescription", "ZFontVN")
        .set("InternalName", "ZFontVN.exe")
        .set("OriginalFilename", "ZFontVN.exe");
    res.compile().expect("failed to compile Windows resource");
}

#[cfg(not(target_os = "windows"))]
fn embed_windows_icon(_ico_path: &std::path::Path) {}

fn main() {
    println!("cargo:rerun-if-changed=assets/logo.svg");
    println!("cargo:rerun-if-changed=build.rs");

    let svg_bytes = fs::read("assets/logo.svg").expect("missing assets/logo.svg");
    let opts = resvg::usvg::Options::default();
    let resolvers = resvg::usvg::Resolvers::default();
    let tree =
        resvg::usvg::Tree::from_data(&svg_bytes, &opts, &resolvers).expect("invalid logo.svg");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("missing OUT_DIR"));
    let ico_path = out_dir.join("icon.ico");

    let mut icon_dir = ico::IconDir::new(ico::ResourceType::Icon);
    for size in [16u32, 32, 48, 256] {
        let rgba = render_svg_rgba(&tree, size);
        let img = ico::IconImage::from_rgba_data(size, size, rgba);
        let entry = ico::IconDirEntry::encode(&img).expect("failed to encode ico entry");
        icon_dir.add_entry(entry);
    }

    let ico_file = File::create(&ico_path).expect("failed to create icon.ico");
    icon_dir.write(ico_file).expect("failed to write icon.ico");
    let _ = fs::copy(&ico_path, "assets/icon.ico");

    let win_rgba = render_svg_rgba(&tree, 64);
    fs::write(out_dir.join("window_icon_64.rgba"), win_rgba)
        .expect("failed to write window_icon_64.rgba");

    embed_windows_icon(&ico_path);
}
