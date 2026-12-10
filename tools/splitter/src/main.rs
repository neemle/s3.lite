// splitter: mechanically split an oversized Rust module file into a directory of small parts.
// Only needs valid syntax (syn), not type-checking. See usage in main().
use std::path::PathBuf;

// ---------------------------------------------------------------- main

fn run() -> R<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut file = None;
    let mut max = 400usize;
    let mut dry = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--max-lines" => {
                i += 1;
                max = args.get(i).and_then(|x| x.parse().ok()).ok_or("--max-lines needs a number")?;
            }
            "--dry-run" => dry = true,
            x => file = Some(PathBuf::from(x)),
        }
        i += 1;
    }
    let file = file.ok_or("usage: splitter <file.rs> --max-lines 400 [--dry-run]")?;
    let stem = file.file_stem().and_then(|s| s.to_str()).ok_or("bad file name")?.to_string();
    if ["mod", "lib", "main"].contains(&stem.as_str()) {
        return Err("refusing to split mod.rs/lib.rs/main.rs".into());
    }
    let directory = file.with_extension("");
    if directory.exists() {
        return Err(format!("{} already exists", directory.display()));
    }
    let source = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
    let plan = build(&source, &stem, max)?;

    println!("{} ({} lines) -> {}/ : {} parts (+mod.rs), header {} lines", file.display(), lines(&source), directory.display(), plan.parts.len(), lines(&plan.header));
    for (i, x) in plan.parts.iter().enumerate() {
        println!("  {}.rs  body {} lines, total {}", part_mod(i, x), lines(&x.body), lines(&part_text(&plan, i)));
        for l in &x.labels {
            println!("      {l}");
        }
    }
    for w in &plan.warns {
        println!("  WARN: {w}");
    }
    check(&source, &plan)?;
    println!("  self-check: OK");
    if dry {
        return Ok(());
    }
    std::fs::create_dir(&directory).map_err(|e| e.to_string())?;
    std::fs::write(directory.join("mod.rs"), mod_rs(&plan)).map_err(|e| e.to_string())?;
    for (i, x) in plan.parts.iter().enumerate() {
        std::fs::write(directory.join(format!("{}.rs", part_mod(i, x))), part_text(&plan, i)).map_err(|e| e.to_string())?;
    }
    std::fs::remove_file(&file).map_err(|e| e.to_string())?;
    println!("  written; removed {}", file.display());
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("splitter: {e}");
        std::process::exit(1);
    }
}

mod ctx;
mod edits;
mod names;
mod plan;
mod verify;

use ctx::{Ctx, Edit, R};
use edits::{apply, cut_after, mk_infos};
use names::{item_name, lines, member_name, nl, snake};
use plan::{PartOut, Plan, build};
use verify::{check, mod_rs, part_mod, part_text};
