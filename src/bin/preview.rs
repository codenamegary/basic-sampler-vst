//! Standalone desktop preview (and optional headless raw RGBA screenshot dumper) for the Slint UI.

use std::fs::File;
use std::io::{BufWriter, Write};

fn main() {
    let mut args = std::env::args().skip(1);
    if let Some(flag) = args.next()
        && (flag == "--dump-raw" || flag == "--dump-raw-armed")
    {
        let out_path = args.next().expect("expected output path after dump flag");
        let armed = flag == "--dump-raw-armed";
        let (rgba, w, h) = sampler::render_preview_rgba(1020, 640, armed);
        let f = File::create(&out_path).expect("create raw screenshot file");
        let mut bw = BufWriter::new(f);
        bw.write_all(&w.to_le_bytes()).expect("write width");
        bw.write_all(&h.to_le_bytes()).expect("write height");
        bw.write_all(&rgba).expect("write rgba");
        println!("Wrote {w}x{h} raw RGBA to {out_path}");
        return;
    }

    sampler::run_preview();
}
