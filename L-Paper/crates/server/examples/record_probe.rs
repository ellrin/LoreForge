//! Manual, synthetic-only smoke test of the public record prompt. No workspace or fallback.
use lore_llm::{LlamaServer, LlamaServerConfig, LlmProvider, LlmRequest};
use pc_core::draft::{lens::Lens, prompts};

#[tokio::main]
async fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let port = args
        .next()
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or("port")?;
    let model = args.next().ok_or("model")?;
    let provider = LlamaServer::new(LlamaServerConfig::llama_server(
        format!("http://127.0.0.1:{port}/v1"),
        model,
    ));
    if args.next().as_deref() == Some("--paragraph") {
        return paragraph_probe(&provider).await;
    }
    let lens = Lens::builtin();
    for (input, expected, unit) in [
        (
            "E1: baseline latency 14.20 ms. E2: cached latency 9.05 ms.",
            ["14.20", "9.05"],
            "ms",
        ),
        (
            "E1 基準 throughput 11.30 items/s。E2 改版 throughput 仍在跑，等資料。",
            ["11.30", "?"],
            "items/s",
        ),
        (
            "E1: reference shift -0.040. E2: proposed shift +0.003. No evidence of significance.",
            ["-0.040", "+0.003"],
            "",
        ),
    ] {
        let p = prompts::record_prompt("Compare two variants", &lens, input, "");
        let req = LlmRequest::prompt(p.system, p.user)
            .json(prompts::record_schema())
            .max_tokens(1600)
            .temperature(0.0);
        let start = std::time::Instant::now();
        let raw = provider.complete(&req).await.map_err(|e| e.to_string())?;
        let Some(v) = lore_llm::json::extract_json(&raw) else {
            println!(
                "{:.1}s invalid JSON ({} bytes)",
                start.elapsed().as_secs_f32(),
                raw.len()
            );
            continue;
        };
        let valid = lore_llm::json::validate(&v, &prompts::record_schema()).is_ok();
        let Ok(r) = prompts::parse_record(&raw, &lens) else {
            println!(
                "{:.1}s schema={valid} parse failed",
                start.elapsed().as_secs_f32()
            );
            continue;
        };
        let results: Vec<_> = r.experiments.iter().map(|e| (&e.id, &e.result)).collect();
        let ordered = results.len() == 2
            && results
                .iter()
                .enumerate()
                .all(|(i, (id, _))| **id == format!("E{}", i + 1));
        let values = ordered
            && results.iter().zip(expected).all(|((_, actual), want)| {
                want == "?" || actual.split_whitespace().next() == Some(want)
            });
        let units = ordered
            && results.iter().zip(expected).all(|((_, actual), want)| {
                want == "?" || unit.is_empty() || actual.split_whitespace().nth(1) == Some(unit)
            });
        let pending = ordered
            && results
                .iter()
                .zip(expected)
                .all(|((_, actual), want)| (want == "?") == (actual.trim() == "?"));
        let labelled = pc_core::draft::fallback::check_labelled(input, &r.experiments).is_ok();
        let import = pc_server::record_import::parse(&v.to_string(), &lens).is_ok();
        println!(
            "{:.1}s schema={valid} import={import} labelled={labelled} values={values} units={units} pending={pending} {results:?}",
            start.elapsed().as_secs_f32()
        );
    }
    Ok(())
}

/// Exercise the real paragraph builder with a checked synthetic hand-off. Never
/// load a user's workspace, write a manuscript, or send text to a fallback.
async fn paragraph_probe(provider: &LlamaServer) -> Result<(), String> {
    use pc_core::{compose, profile::Profile};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../private-example/PaperComposer/profile");
    let (profile, _) = Profile::load(&root)?;
    let lens = Lens::builtin();
    for (result, points, want) in [
        (
            "9.05",
            "Report both measurements. Limit the conclusion to this workload.",
            vec!["14.20", "9.05"],
        ),
        (
            "?",
            "The second run is still pending. No comparison is possible yet.",
            vec!["14.20"],
        ),
    ] {
        let mut v: serde_json::Value =
            serde_json::from_str(include_str!("../../../docs/record-example.json")).unwrap();
        v["summary"] = "Cache latency on one workload.".into();
        v["experiments"][1]["result"] = result.into();
        v["tables"][0]["rows"][1][1] = result.into();
        let record = pc_server::record_import::parse(&v.to_string(), &lens)?;
        let measurements = record
            .experiments
            .iter()
            .map(|e| format!("{}: {} {}", e.title, e.metrics, e.result))
            .collect::<Vec<_>>()
            .join("\n");
        let request: compose::ComposeRequest = serde_json::from_value(serde_json::json!({
            "section":"Results","min_words":12,"max_words":55,
            "points":format!("On the same workload:\n{measurements}\n{points}"),
            "key_value":"Latency with and without caching"
        }))
        .map_err(|e| e.to_string())?;
        let pts = compose::parse_points(&request.points);
        let refs = compose::reference_phrases(&profile, &request, &pts);
        let p = compose::build_prompt(&profile, &request, &pts, &refs, "");
        let req = LlmRequest::prompt(p.system, p.user)
            .json(compose::reply_schema())
            .max_tokens(600)
            .temperature(0.0);
        let start = std::time::Instant::now();
        let raw = provider.complete(&req).await.map_err(|e| e.to_string())?;
        let Some(value) = lore_llm::json::extract_json(&raw) else {
            println!("invalid JSON");
            continue;
        };
        if lore_llm::json::validate(&value, &compose::reply_schema()).is_err() {
            println!("schema failed");
            continue;
        }
        let Ok(mut draft) = compose::parse_draft(&raw) else {
            println!("empty paragraph");
            continue;
        };
        let check = compose::check_draft(&profile, &request, &pts, &refs, &mut draft);
        let text = draft
            .sentences
            .iter()
            .map(|s| s.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let report = lore_notation::check_document(
            lore_notation::Document::from_str("demo.tex", &text),
            &Default::default(),
            &Default::default(),
        );
        let mut got = pc_core::draft::fallback::measurement_tokens(&text);
        got.sort();
        let mut expected = want;
        expected.sort();
        println!(
            "{:.1}s case={result} numbers={} draft={} notation={} text={text:?}",
            start.elapsed().as_secs_f32(),
            got == expected,
            check.ok(),
            report.issues.len()
        );
    }
    Ok(())
}
