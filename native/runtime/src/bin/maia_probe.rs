use chesspilot_runtime::human_gm;
use std::{
    io::{self, BufRead, Write},
    path::Path,
    time::Duration,
};

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() == 4 && args[0] == "--worker" {
        let result = worker(&args[1], &args[2], &args[3]);
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if args.len() == 3 && args[0] == "--verify-private" {
        match human_gm::ProbeEngine::load_private(Path::new(&args[1]), Path::new(&args[2])) {
            Ok((_, model)) => println!("Verified {model}"),
            Err(error) => { eprintln!("{error}"); std::process::exit(1); }
        }
        return;
    }
    if args.len() < 6 {
        eprintln!(
            "Usage: maia_probe ONNX SHA256 ORT_LIB ROOT_FEN SELF_RATING OPP_RATING [UCI_MOVE ...]"
        );
        std::process::exit(2);
    }
    let result = (|| -> Result<_, String> {
        let parse = |index: usize| {
            args[index]
                .parse::<u16>()
                .map_err(|_| "Invalid rating".to_owned())
        };
        human_gm::probe(
            Path::new(&args[0]),
            &args[1],
            Path::new(&args[2]),
            &args[3],
            &args[6..],
            [parse(4)?, parse(5)?],
            Duration::from_secs(60),
        )
    })();
    match result {
        Ok(report) => println!("{report}"),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

fn worker(graph: &str, digest: &str, runtime: &str) -> Result<(), String> {
    let mut engine = human_gm::ProbeEngine::load(Path::new(graph), digest, Path::new(runtime))?;
    let mut stdout = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        let result = (|| -> Result<_, String> {
            if line.len() > 65536 {
                return Err("Benchmark request is too large".into());
            }
            let data: serde_json::Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
            let fen = data["fen"].as_str().ok_or("Missing FEN")?;
            let history = data["moves"]
                .as_array()
                .ok_or("Missing moves")?
                .iter()
                .map(|v| v.as_str().map(str::to_owned).ok_or("Invalid move"))
                .collect::<Result<Vec<_>, _>>()?;
            let rating = |key: &str| {
                data[key]
                    .as_u64()
                    .and_then(|x| u16::try_from(x).ok())
                    .ok_or("Invalid rating")
            };
            let ms = |key: &str| {
                data[key]
                    .as_u64()
                    .map(Duration::from_millis)
                    .ok_or("Invalid clock")
            };
            engine.choose(
                fen,
                &history,
                [rating("own")?, rating("opponent")?],
                ms("remaining_ms")?,
                ms("increment_ms")?,
            )
        })();
        let response = result.unwrap_or_else(|error| serde_json::json!({"error": error}));
        writeln!(stdout, "{response}")
            .and_then(|_| stdout.flush())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}
