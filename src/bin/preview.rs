//! Standalone desktop preview (and optional headless raw RGBA screenshot dumper) for the Slint UI.

use std::error::Error;
use std::fs::File;
use std::io::{BufWriter, Write};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    if let Some(flag) = args.next()
        && (flag == "--dump-raw" || flag == "--dump-raw-armed")
    {
        let out_path = args
            .next()
            .ok_or("missing output path after --dump-raw flag")?;
        let armed = flag == "--dump-raw-armed";
        let (rgba, w, h) = sampler::render_preview_rgba(1020, 640, armed)
            .ok_or("failed to initialize Slint software preview surface")?;
        let f = File::create(&out_path)?;
        let mut bw = BufWriter::new(f);
        bw.write_all(&w.to_le_bytes())?;
        bw.write_all(&h.to_le_bytes())?;
        bw.write_all(&rgba)?;
        bw.flush()?;
        println!("Wrote {w}x{h} raw RGBA to {out_path}");
        return Ok(());
    }

    sampler::run_preview()
}
