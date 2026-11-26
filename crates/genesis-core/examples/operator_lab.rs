//! Propose and audition a local composite, then export the expanded genome.
//! Example: cargo run --example operator_lab -- operator.json > audition.json
use genesis_core::composite::{Definition, Registry};
use std::{
    fs::File,
    io::{Read, Write},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("expected a local definition file")?;
    let mut bytes = Vec::new();
    File::open(path)?.take(65537).read_to_end(&mut bytes)?;
    if bytes.len() > 65536 {
        return Err("operator definition exceeds 64 KiB".into());
    }
    let definition: Definition = serde_json::from_slice(&bytes)?;
    let mut registry = Registry::default();
    let candidate = registry.propose(definition).map_err(|e| format!("{e:?}"))?;
    let probe = candidate.probe().map_err(|e| format!("{e:?}"))?;
    let receipt = probe.render().map_err(|e| format!("{e:?}"))?;
    registry
        .approve(candidate, &receipt)
        .map_err(|e| format!("{e:?}"))?;
    eprintln!("{}", serde_json::to_string(&receipt)?);
    let mut writer = std::io::stdout().lock();
    serde_json::to_writer_pretty(&mut writer, &probe.genome)?;
    writeln!(writer)?;
    Ok(())
}
