#![forbid(unsafe_code)]

const _: () = assert!(
    cfg!(panic = "unwind"),
    "a panic is reported per file, which needs the unwind strategy"
);

fn main() {
    rust_formatter::cli::cargo_main();
}
