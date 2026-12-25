#![forbid(unsafe_code)]

use std::{path::PathBuf, process::ExitCode};

use clap::{Parser, Subcommand};
use metamorphia_core::{Filter, MorphParams, MorphWarps, render};
use metamorphia_io::{Format, Project, load, save};

#[derive(Parser)]
#[command(version, about = "Point-driven image morphing")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Renders evenly spaced frames from image A (first frame) to image B (last frame).
    Render {
        a: PathBuf,
        b: PathBuf,
        /// Project file with the control points.
        #[arg(long)]
        points: PathBuf,
        #[arg(long, default_value_t = 5, value_parser = clap::value_parser!(u32).range(2..=100_000))]
        frames: u32,
        /// Output folder; frames are named frame.0001.<format> and so on.
        #[arg(long, default_value = "out")]
        out: PathBuf,
        /// png, tif or exr.
        #[arg(long, default_value = "png")]
        format: String,
    },
}

fn main() -> ExitCode {
    let Command::Render { a, b, points, frames, out, format } = Cli::parse().command;
    match run(a, b, points, frames, out, format) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(
    a: PathBuf,
    b: PathBuf,
    points: PathBuf,
    frames: u32,
    out: PathBuf,
    format: String,
) -> Result<(), Box<dyn std::error::Error>> {
    if Format::from_path(&PathBuf::from("x").with_extension(&format)).is_none() {
        return Err(format!("unknown format {format:?}; use png, tif or exr").into());
    }
    let spec = Project::load(&points)?.spec;
    let (a, b) = (load(&a)?, load(&b)?);
    std::fs::create_dir_all(&out)?;
    for i in 0..frames {
        let t = i as f32 / (frames - 1) as f32;
        let params = MorphParams { filter: Filter::Bicubic, ..MorphParams::linked(t) };
        let sizes = ((a.width(), a.height()), (b.width(), b.height()));
        let folded: usize = MorphWarps::new(&spec, sizes.0, sizes.1, t, params.lattice_step)?
            .folds()
            .iter()
            .map(|f| f.folded_cells)
            .sum();
        if folded > 0 {
            eprintln!("warning: t={t:.3}: the points fold the image over itself in {folded} cells");
        }
        let path = out.join(format!("frame.{:04}.{format}", i + 1));
        save(&path, &render(&a, &b, &spec, params)?)?;
        println!("{} t={t:.3}", path.display());
    }
    Ok(())
}
