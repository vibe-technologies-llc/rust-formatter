use std::{hint::black_box, path::PathBuf};

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use rust_formatter::{TargetKind, selection::collapse_targets};

fn files(count: usize) -> Vec<TargetKind> {
    (0..count)
        .map(|index| {
            let path = PathBuf::from("/rf-collapse-bench")
                .join(format!("c{}", index % 200))
                .join("src")
                .join(format!("m{}", index / 200))
                .join(format!("f{index}.rs"));

            TargetKind::SingleFile(path)
        })
        .collect()
}

fn collapsing(c: &mut Criterion) {
    let mut group = c.benchmark_group("collapse_targets");

    for count in [7_500, 15_000, 30_000] {
        let targets = files(count);

        group.bench_with_input(
            BenchmarkId::from_parameter(count),
            &targets,
            |b, targets| {
                b.iter(|| black_box(collapse_targets(black_box(targets.clone()), false)));
            },
        );
    }

    group.finish();
}

criterion_group!(benches, collapsing);
criterion_main!(benches);
