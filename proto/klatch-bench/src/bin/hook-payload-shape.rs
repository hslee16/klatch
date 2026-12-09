//! `hook-payload-shape [--payloads DIR] [--transcripts DIR] [--envelope N]`: measure, never block (#2560).
//!
//! `--payloads DIR` reads every `*.json` file in DIR as one captured `PreToolUse` input and prints its size and the
//! order of its top-level keys. `--transcripts DIR` walks DIR for Claude Code transcript `*.jsonl` files and prints the
//! size spread of each tool call's input (sizes and tool names only; no text is kept or printed), plus how many calls
//! would put the whole hook input over klatch's 1 MiB cap once the `--envelope` bytes of the other keys are added.
//! Run by hand; it is not part of CI or the gate and it never writes anything.

use klatch_bench::payload_shape::{bigger_before, key_order, percentile, tool_use_sizes};
use std::collections::BTreeMap;
use std::io::BufRead;
use std::path::{Path, PathBuf};

const CAP: usize = 1 << 20;

fn files(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, ext, out);
        } else if p.extension().is_some_and(|x| x == ext) {
            out.push(p);
        }
    }
}

fn payloads(dir: &Path) {
    let mut found = Vec::new();
    files(dir, "json", &mut found);
    found.sort();
    let mut orders: BTreeMap<String, usize> = BTreeMap::new();
    for f in &found {
        let Ok(bytes) = std::fs::read(f) else {
            continue;
        };
        let order = key_order(&bytes);
        let names: Vec<&str> = order.iter().map(|(k, _)| k.as_str()).collect();
        println!("payload {} bytes, keys: {}", bytes.len(), names.join(","));
        *orders.entry(names.join(",")).or_default() += 1;
        if let Some(big) = bigger_before(&order, "agent_id", CAP / 2) {
            println!(
                "  a value over {} bytes comes before agent_id: {big}",
                CAP / 2
            );
        }
        if let Some(i) = order.iter().position(|(k, _)| k == "tool_input") {
            let a = order.iter().position(|(k, _)| k == "agent_id");
            println!("  tool_input is key {i}; agent_id is key {a:?}");
        }
    }
    println!(
        "{} payloads, {} distinct key orders",
        found.len(),
        orders.len()
    );
}

fn transcripts(dir: &Path, envelope: usize) {
    let mut found = Vec::new();
    files(dir, "jsonl", &mut found);
    let mut by_tool: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for f in &found {
        let Ok(file) = std::fs::File::open(f) else {
            continue;
        };
        for line in std::io::BufReader::new(file).lines().map_while(Result::ok) {
            if !line.contains("\"tool_use\"") {
                continue;
            }
            for (tool, size) in tool_use_sizes(&line) {
                by_tool.entry(tool).or_default().push(size);
            }
        }
    }
    let mut all: Vec<usize> = by_tool.values().flatten().copied().collect();
    let over = |v: &[usize], at: usize| v.iter().filter(|s| **s + envelope > at).count();
    println!(
        "{} transcripts, {} tool calls, envelope {envelope} bytes",
        found.len(),
        all.len()
    );
    println!("tool: count p50 p90 p99 max over-256KiB over-512KiB over-1MiB (input bytes)");
    for (tool, sizes) in &mut by_tool {
        let (p50, p90, p99) = (
            percentile(sizes, 50),
            percentile(sizes, 90),
            percentile(sizes, 99),
        );
        let max = sizes.last().copied().unwrap_or(0);
        println!(
            "{tool}: {} {p50} {p90} {p99} {max} {} {} {}",
            sizes.len(),
            over(sizes, CAP / 4),
            over(sizes, CAP / 2),
            over(sizes, CAP)
        );
    }
    println!(
        "all: {} p50 {} p90 {} p99 {} max {} over-256KiB {} over-512KiB {} over-1MiB {}",
        all.len(),
        percentile(&mut all, 50),
        percentile(&mut all, 90),
        percentile(&mut all, 99),
        all.last().copied().unwrap_or(0),
        over(&all, CAP / 4),
        over(&all, CAP / 2),
        over(&all, CAP)
    );
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut pay, mut tr, mut envelope) = (None, None, 800usize);
    while let Some(a) = args.next() {
        let mut value = |f: &str| {
            args.next().unwrap_or_else(|| {
                eprintln!("hook-payload-shape: {f} needs a value");
                std::process::exit(2)
            })
        };
        match a.as_str() {
            "--payloads" => pay = Some(PathBuf::from(value("--payloads"))),
            "--transcripts" => tr = Some(PathBuf::from(value("--transcripts"))),
            "--envelope" => envelope = value("--envelope").parse().unwrap_or(800),
            other => {
                eprintln!("hook-payload-shape: unknown argument {other}");
                std::process::exit(2);
            }
        }
    }
    if pay.is_none() && tr.is_none() {
        eprintln!("usage: hook-payload-shape [--payloads DIR] [--transcripts DIR] [--envelope N]");
        std::process::exit(2);
    }
    if let Some(d) = pay {
        payloads(&d);
    }
    if let Some(d) = tr {
        transcripts(&d, envelope);
    }
}
