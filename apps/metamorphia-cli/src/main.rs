#![forbid(unsafe_code)]

use std::{io::Write, path::PathBuf, process::ExitCode};

use clap::{Parser, Subcommand};
use metamorphia_io::{Format, Project, Sequence, load};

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
        /// Output folder; existing frames are replaced. Frames are named frame.0001.<format> and so on.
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
    let Some(format) = Format::from_extension(&format) else {
        return Err(format!("unknown format {format:?}; use png, tif or exr").into());
    };
    let spec = Project::load(&points)?.spec;
    let (a, b) = (load(&a)?, load(&b)?);
    Sequence { folder: out, frames, format }.export(&a, &b, &spec, |frame| {
        if frame.folded_cells > 0 {
            eprintln!(
                "warning: t={:.3}: the points fold the image over itself in {} cells",
                frame.t, frame.folded_cells
            );
        }
        // Whoever reads the list may stop early; the frames are still wanted.
        let _ = writeln!(std::io::stdout(), "{} t={:.3}", frame.path.display(), frame.t);
        true
    })?;
    Ok(())
}
