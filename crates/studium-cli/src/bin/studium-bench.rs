//! Performance benchmark harness. Writes docs/benchmarks.json.
//! Run: cargo run --release -p studium-cli --bin studium-bench -- [corpus_size]

use std::time::Instant;

use studium_core::model::{Creator, CreatorName, Item, ItemKind};
use studium_store::Store;

const WORDS: [&str; 202] = [
    "study",
    "model",
    "analysis",
    "theory",
    "method",
    "result",
    "experiment",
    "data",
    "system",
    "process",
    "structure",
    "function",
    "measure",
    "field",
    "energy",
    "state",
    "effect",
    "rate",
    "value",
    "parameter",
    "sample",
    "control",
    "group",
    "test",
    "signal",
    "noise",
    "error",
    "bias",
    "variance",
    "distribution",
    "hypothesis",
    "evidence",
    "correlation",
    "causal",
    "inference",
    "estimate",
    "regression",
    "bayesian",
    "prior",
    "posterior",
    "likelihood",
    "sampling",
    "monte",
    "carlo",
    "simulation",
    "optimization",
    "convex",
    "linear",
    "algebra",
    "matrix",
    "vector",
    "space",
    "basis",
    "eigenvalue",
    "decomposition",
    "factorization",
    "learning",
    "training",
    "network",
    "layer",
    "node",
    "weight",
    "activation",
    "loss",
    "optimizer",
    "batch",
    "epoch",
    "dataset",
    "feature",
    "embedding",
    "token",
    "sequence",
    "context",
    "window",
    "head",
    "encoder",
    "decoder",
    "residual",
    "normalization",
    "dropout",
    "regularization",
    "accuracy",
    "precision",
    "recall",
    "f1",
    "auc",
    "benchmark",
    "baseline",
    "ablation",
    "hyperparameter",
    "residue",
    "amino",
    "acid",
    "alignment",
    "domain",
    "motif",
    "binding",
    "ligand",
    "receptor",
    "enzyme",
    "catalysis",
    "kinetics",
    "thermodynamics",
    "free",
    "qubit",
    "gate",
    "circuit",
    "measurement",
    "decoherence",
    "entanglement",
    "spin",
    "gauge",
    "symmetry",
    "breaking",
    "phase",
    "transition",
    "critical",
    "exponent",
    "universality",
    "carbon",
    "emission",
    "temperature",
    "precipitation",
    "ice",
    "ocean",
    "current",
    "atmosphere",
    "aerosol",
    "radiation",
    "forcing",
    "feedback",
    "sensitivity",
    "projection",
    "scenario",
    "gene",
    "expression",
    "transcription",
    "translation",
    "mutation",
    "variant",
    "allele",
    "population",
    "evolution",
    "selection",
    "drift",
    "migration",
    "speciation",
    "phylogeny",
    "tree",
    "cell",
    "membrane",
    "organelle",
    "mitochondria",
    "ribosome",
    "nucleus",
    "cytoplasm",
    "metabolism",
    "pathway",
    "metabolite",
    "flux",
    "substrate",
    "product",
    "inhibitor",
    "activator",
    "antigen",
    "antibody",
    "immune",
    "response",
    "tcell",
    "bcell",
    "epitope",
    "adjuvant",
    "parser",
    "lexer",
    "syntax",
    "semantics",
    "type",
    "checker",
    "codegen",
    "register",
    "allocation",
    "instruction",
    "pipeline",
    "cache",
    "memory",
    "latency",
    "bandwidth",
    "proof",
    "lemma",
    "corollary",
    "axiom",
    "definition",
    "conjecture",
    "induction",
    "topology",
    "manifold",
    "homotopy",
    "homology",
    "cohomology",
    "fiber",
    "bundle",
    "sheaf",
];

// Zipfian corpus: 200 topic keywords plus a 4000-word background
// vocabulary with frequency proportional to 1/rank. Each document draws
// most words from its topic, which is how real papers read, so a two-word
// topic query matches a small fraction of the library.
fn zipf_word(state: &mut u64) -> &'static str {
    // 4000 synthetic background stems; rank-frequency zipf draw.
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442693407);
    let draw = (*state >> 33) as f64 / (1u64 << 31) as f64;
    // inverse CDF approximation for zipf s=1.1 over 4000 words
    let rank = ((1.0 - draw).powf(-10.0)).min((WORDS.len() - 1) as f64) as usize;
    WORDS[rank]
}

const TOPICS: [&str; 20] = [
    "attention",
    "transformer",
    "protein",
    "folding",
    "quantum",
    "entropy",
    "genome",
    "diffusion",
    "gradient",
    "theorem",
    "lattice",
    "plasma",
    "catalyst",
    "neuron",
    "kernel",
    "tensor",
    "climate",
    "glacier",
    "vaccine",
    "compiler",
];

fn word_stream(seed: u64, words: usize) -> String {
    let mut state = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    let topic_a = TOPICS[(seed as usize) % TOPICS.len()];
    let topic_b = TOPICS[(seed as usize / TOPICS.len()) % TOPICS.len()];
    let mut out = String::with_capacity(words * 7);
    for i in 0..words {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let roll = (state >> 40) % 100;
        let word = if roll < 12 {
            topic_a
        } else if roll < 20 {
            topic_b
        } else {
            zipf_word(&mut state)
        };
        out.push_str(word);
        out.push(' ');
        let _ = i;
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
            format!(
                "{} study number {i}",
                ["attention", "protein", "quantum", "climate"][i % 4]
            )
            .into(),
        );
        item.fields
            .insert("date".into(), format!("{}", 1970 + (i % 55)).into());
        item.fields
            .insert("_fullText".into(), word_stream(i as u64, 2000).into());
        item.creators.push(Creator {
            name: CreatorName::Person {
                first: format!("First{i}"),
                last: format!("Last{}", i % 977),
            },
            role: studium_core::model::CreatorRole::Author,
            order: 0,
        });
        store.upsert_item(&item).expect("insert");
    }
    let insert_elapsed = t0.elapsed();

    // Warm the cache, then time a series of lookups.
    let _ = store.search("attention", 25).expect("warm");
    let queries = [
        "attention transformer",
        "protein folding",
        "quantum entropy lattice",
        "climate glacier",
        "nonexistentxyzzy",
        "study model analysis",
    ];
    let mut timings = Vec::new();
    for q in queries {
        let start = Instant::now();
        let hits = store.search(q, 25).expect("search");
        let elapsed = start.elapsed();
        timings.push(
            serde_json::json!({ "query": q, "hits": hits.len(), "micros": elapsed.as_micros() }),
        );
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
        (
            "attention",
            "/home/ubuntu/studium-demo-data/papers/1706.03762.pdf",
        ),
        (
            "diffusion",
            "/home/ubuntu/studium-demo-data/papers/2006.11239.pdf",
        ),
        (
            "resnet",
            "/home/ubuntu/studium-demo-data/papers/1512.03385.pdf",
        ),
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
    let corpus: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(100_000);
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
    std::fs::write(
        "docs/benchmarks.json",
        serde_json::to_string_pretty(&out).unwrap(),
    )
    .unwrap();
    println!("wrote docs/benchmarks.json");
}
