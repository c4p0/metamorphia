//! Lattice error against the exact spline, by cell size and by how close the points are.
//! Run: cargo run --release -p metamorphia-core --example lattice_error
use metamorphia_core::*;

fn main() {
    let (w, h) = (1920usize, 1080usize);
    let mut state = 7u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    println!("spacing step   p50      p99      max   (px, 40 points moving up to 20 px per axis)");
    for spacing in [0.0, 20.0, 60.0, 120.0] {
        let mut from: Vec<DVec2> = Vec::new();
        while from.len() < 40 {
            let p = DVec2::new(next() * w as f64, next() * h as f64);
            if from.iter().all(|q| q.distance(p) >= spacing) {
                from.push(p);
            }
        }
        let to: Vec<_> = from.iter().map(|p| *p + DVec2::new(next() - 0.5, next() - 0.5) * 40.0).collect();
        let [exact] = ThinPlateSpline::fit(&from, [&to], 0.0).unwrap();
        for step in [16, 8, 4, 2] {
            let lattice = Lattice::new(&exact, w, h, step);
            let mut errors: Vec<f64> = (0..h)
                .step_by(3)
                .flat_map(|y| (0..w).step_by(3).map(move |x| DVec2::new(x as f64 + 0.5, y as f64 + 0.5)))
                .map(|p| exact.map(p).distance(lattice.map(p)))
                .collect();
            errors.sort_by(f64::total_cmp);
            let at = |q: f64| errors[((errors.len() - 1) as f64 * q) as usize];
            println!("{spacing:7} {step:4} {:.5}  {:.5}  {:.5}", at(0.5), at(0.99), at(1.0));
        }
    }
}
