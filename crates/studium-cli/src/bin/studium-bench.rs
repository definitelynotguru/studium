//! Performance benchmark harness. Writes docs/benchmarks.json.
//! Run: cargo run --release -p studium-cli --bin studium-bench -- [corpus_size]

use std::time::Instant;

use studium_core::model::{Creator, CreatorName, Item, ItemKind};
use studium_store::Store;

fn word_stream(seed: u64, words: usize) -> String {
    // Deterministic pseudo-random vocabulary so the corpus is reproducible.
    let vocab = [
        "attention", "transformer", "neural", "network", "protein", "folding", "quantum",
        "entropy", "genome", "diffusion", "gradient", "theorem", "lattice", "plasma",
        "catalyst", "neuron", "kernel", "tensor", "topology", "vaccine", "climate",
        "photosynthesis", "semiconductor", "metabolism", "compiler", "ontology", " glacier",
        "mitochondria", "superconductor", "perovskite",
    ];
    let mut state = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    let mut out = String::with_capacity(words * 7);
    for _ in 0..words {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        out.push_str(vocab[(state >> 33) as usize % vocab.len()]);
        out.push(' ');
    }
    out
}

fn bench_insert_and_search(corpus: usize) -> serde_json::Value {
    let dir = std::path::PathBuf::from("/tmp/studium-bench-corpus");
    let reuse = std::env::var("BENCH_REUSE_DB").is_ok() && dir.join("bench.db").exists();
    if !reuse {
        let _ = std::fs::remove_dir_all(&dir);
    }
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("bench.db");
    let mut store = Store::open(&db).expect("open bench db");
    let library = store.ensure_library("bench").expect("library");

    let t0 = Instant::now();
    for i in 0..if reuse { 0 } else { corpus } {
        let mut item = Item::new(library, ItemKind::JournalArticle);
        item.fields.insert(
            "title".into(),
            format!("{} study number {i}", ["attention", "protein", "quantum", "climate"][i % 4]).into(),
        );
        item.fields.insert("date".into(), format!("{}", 1970 + (i % 55)).into());
        item.fields.insert("_fullText".into(), word_stream(i as u64, 2000).into());
        item.creators.push(Creator {
            name: CreatorName::Person { first: format!("First{i}"), last: format!("Last{}", i % 977) },
            role: studium_core::model::CreatorRole::Author,
            order: 0,
        });
        store.upsert_item(&item).expect("insert");
    }
    let insert_elapsed = t0.elapsed();

    // Warm the cache, then time a series of lookups.
    let _ = store.search("attention", 25).expect("warm");
    let queries = ["attention transformer", "protein folding", "quantum entropy lattice", "climate glacier", "nonexistentxyzzy"];
    let mut timings = Vec::new();
    for q in queries {
        let start = Instant::now();
        let hits = store.search(q, 25).expect("search");
        let elapsed = start.elapsed();
        timings.push(serde_json::json!({ "query": q, "hits": hits.len(), "micros": elapsed.as_micros() }));
    }
    let db_bytes = std::fs::metadata(&db).map(|m| m.len()).unwrap_or(0);
    serde_json::json!({
        "corpus": corpus,
        "insert_total_ms": insert_elapsed.as_millis(),
        "insert_per_sec": if reuse { 0 } else { (corpus as f64 / insert_elapsed.as_secs_f64().max(0.001)) as u64 },
        "db_bytes": db_bytes,
        "queries": timings,
    })
}

fn bench_pdf_render() -> serde_json::Value {
    let papers = [
        ("attention", "/home/ubuntu/studium-demo-data/papers/1706.03762.pdf"),
        ("diffusion", "/home/ubuntu/studium-demo-data/papers/2006.11239.pdf"),
        ("resnet", "/home/ubuntu/studium-demo-data/papers/1512.03385.pdf"),
    ];
    let mut results = Vec::new();
    for (name, path) in papers {
        if !std::path::Path::new(path).exists() {
            continue;
        }
        if studium_pdf::PdfiumEngine::availability().is_err() {
            continue;
        }
        let service = studium_pdf::PdfRenderService::with_cache(1, 0);
        let pages = 8u32;
        let width = 1632u32; // roughly scale 2 on a letter-width page
        // warmup page 0 once
        let _ = service.render(path, 0, width).wait();
        let start = Instant::now();
        for p in 0..pages {
            let _ = service.render(path, p, width).wait().expect("render");
        }
        let el = start.elapsed();
        results.push(serde_json::json!({
            "paper": name,
            "pages": pages,
            "target_width": width,
            "ms_per_page": (el.as_secs_f64() * 1000.0 / pages as f64 * 10.0).round() / 10.0,
        }));
    }
    serde_json::json!(results)
}

fn main() {
    let corpus: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(100_000);
    println!("benchmark corpus: {corpus} items");
    let index = bench_insert_and_search(corpus);
    println!("index+search done");
    let render = bench_pdf_render();
    println!("render done");
    let out = serde_json::json!({
        
        "machine": std::env::var("BENCH_MACHINE").unwrap_or_else(|_| "unlabeled".into()),
        "index_search": index,
        "pdf_render": render,
    });
    std::fs::write("docs/benchmarks.json", serde_json::to_string_pretty(&out).unwrap()).unwrap();
    println!("wrote docs/benchmarks.json");
}
