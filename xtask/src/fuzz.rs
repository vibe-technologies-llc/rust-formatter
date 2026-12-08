use std::{fs, num::NonZeroUsize, path::Path, process::ExitCode};

use clap::{Args, ValueEnum};

use crate::{
    cargo,
    error::{Error, Result},
    presets::TOML_PRESETS,
    tree,
};

const TOML_FIXTURES: &str = "tests/fixtures";
const TOML_SUFFIX: &str = ".toml.in";
const TOML_DEPTH: usize = 1;
const RUST_FIXTURES: &str = "tests/expected/rust/default";
const RUST_SUFFIX: &str = ".out";
const RUST_DEPTH: usize = 4;
const SHIPPED_PASS_SELECTOR: u8 = 0b011;

#[derive(Clone, Copy, ValueEnum)]
enum Target {
    FormatToml,
    RustPass,
}

impl Target {
    fn name(self) -> &'static str {
        match self {
            Self::FormatToml => "format_toml",
            Self::RustPass => "rust_pass",
        }
    }

    fn fixtures(self) -> (&'static str, &'static str, usize) {
        match self {
            Self::FormatToml => (TOML_FIXTURES, TOML_SUFFIX, TOML_DEPTH),
            Self::RustPass => (RUST_FIXTURES, RUST_SUFFIX, RUST_DEPTH),
        }
    }

    fn cargo_fuzz_flags(self) -> &'static [&'static str] {
        match self {
            Self::FormatToml => &[],
            Self::RustPass => &["--no-cfg-fuzzing"],
        }
    }

    fn selectors(self) -> Vec<u8> {
        match self {
            Self::FormatToml => (0u8..).zip(TOML_PRESETS).map(|(index, _)| index).collect(),
            Self::RustPass => vec![SHIPPED_PASS_SELECTOR],
        }
    }
}

#[derive(Args)]
pub struct Options {
    #[arg(
        long,
        value_enum,
        default_value = "format-toml",
        help = "Which fuzz target runs"
    )]
    target: Target,
    #[arg(
        long,
        default_value_t = 300,
        help = "How long libFuzzer runs, in seconds"
    )]
    seconds: u64,
    #[arg(long, default_value_t = NonZeroUsize::MIN, help = "How many fuzzing jobs run at once")]
    jobs: NonZeroUsize,
}

pub fn run(options: &Options) -> Result<ExitCode> {
    let root = cargo::repo_root();
    let target = options.target.name();

    let corpus = root.join("fuzz/corpus").join(target);
    let dictionary = root
        .join("fuzz/dictionaries")
        .join(format!("{target}.dict"));

    fs::create_dir_all(&corpus).map_err(Error::io(&corpus))?;

    let seeded = seed(root, options.target, &corpus)?;

    println!("==> seeded {seeded} inputs into {}", corpus.display());

    println!("==> fuzzing {target} for {}s", options.seconds);

    let status = cargo::status(
        cargo::cargo()
            .current_dir(root)
            .args(["+nightly", "fuzz", "run"])
            .args(options.target.cargo_fuzz_flags())
            .args([target, "--jobs"])
            .arg(options.jobs.to_string())
            .arg("--")
            .arg(format!("-max_total_time={}", options.seconds))
            .arg(format!("-dict={}", dictionary.display()))
            .arg("-print_final_stats=1"),
    )?;
    Ok(cargo::exit_code(status))
}

fn seed(root: &Path, target: Target, corpus: &Path) -> Result<usize> {
    let (fixtures, suffix, depth) = target.fixtures();
    let fixtures = root.join(fixtures);
    let selectors = target.selectors();

    let mut seeded = 0;

    for fixture in tree::files_with_suffix(&fixtures, suffix, depth)? {
        let name = fixture
            .strip_prefix(&fixtures)
            .unwrap_or(&fixture)
            .to_string_lossy()
            .trim_end_matches(suffix)
            .replace(['/', '\\'], "-");
        let body = fs::read(&fixture).map_err(Error::io(&fixture))?;

        for &selector in &selectors {
            let seed = corpus.join(format!("{name}-{selector}"));
            let input: Vec<u8> = std::iter::once(selector)
                .chain(body.iter().copied())
                .collect();

            fs::write(&seed, input).map_err(Error::io(&seed))?;
            seeded += 1;
        }
    }
    Ok(seeded)
}
