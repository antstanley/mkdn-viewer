use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use std::time::Duration;
use viewer_benchmarks::{Corpus, Table, open};

fn corpus(c: &mut Criterion) {
    let files = Corpus::discover();
    let mut g = c.benchmark_group("open");
    for (name, paths) in files.cases() {
        g.throughput(Throughput::Bytes(
            paths.iter().map(|p| p.metadata().unwrap().len()).sum(),
        ));
        g.bench_function(name, |b| {
            b.iter(|| {
                for path in &paths {
                    open(path, None);
                }
            })
        });
    }
    g.finish();
    if std::env::var_os("MKDN_STRESS").is_some() {
        let path = viewer_benchmarks::combined();
        let mut stress = c.benchmark_group("stress");
        stress
            .sample_size(10)
            .sampling_mode(criterion::SamplingMode::Flat);
        stress.bench_function("combined", |b| b.iter(|| open(&path, None)));
        stress.finish();
    }
    let table = Table::open(files.tables.last().unwrap());
    c.bench_function("table/sort_filter", |b| b.iter(|| table.query()));
}
criterion_group! {
    name=benches;
    config=Criterion::default().sample_size(20).warm_up_time(Duration::from_secs(1)).measurement_time(Duration::from_secs(3));
    targets=corpus
}
criterion_main!(benches);
