//! Manage explicit local policy checkpoints or use a saved contextual policy
//! to discover an archive. No command reads user preferences or host state.
use genesis_core::{
    evolution::{Archive, Protection, Sequence, ACTIONS},
    ir::{compile, Genome},
    meta::{retained_proposal, Configuration, ContextPolicy, ContextSelector},
};
use serde::Serialize;
use std::{
    fs::{self, File},
    io::{Read, Write},
};
type Error = Box<dyn std::error::Error>;

fn load(path: &str) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 1024 * 1024 {
        return Err("checkpoint or genome exceeds 1 MiB".into());
    }
    Ok(bytes)
}
fn read_model(path: &str) -> Result<ContextPolicy, Error> {
    ContextPolicy::restore(&load(path)?)
        .map_err(|e| format!("invalid discovery policy: {e:?}").into())
}
fn save(path: &str, value: &impl Serialize) -> Result<(), Error> {
    // Serialize completely before reserving a new output. Rollback is a saved
    // immutable checkpoint; no command rewrites an existing policy or project.
    let bytes = serde_json::to_vec(value)?;
    let mut f = File::create_new(path)?;
    if let Err(e) = f.write_all(&bytes).and_then(|_| f.sync_all()) {
        drop(f);
        fs::remove_file(path)?;
        return Err(e.into());
    }
    Ok(())
}
fn discover(
    model: ContextPolicy,
    config: Configuration,
    mode: &str,
    seed: u64,
    input: &[String],
    out: &str,
) -> Result<(), Error> {
    let retained = match mode {
        "founder-retention" => true,
        "pooled" => false,
        _ => return Err("choose pooled (v3) or founder-retention (v4)".into()),
    };
    if input.is_empty() || input.len() > 16 {
        return Err("provide 1 to 16 founder genome files".into());
    }
    let mut founders = Vec::<Genome>::new();
    for path in input {
        let g = serde_json::from_slice(&load(path)?)?;
        compile(&g).map_err(|e| format!("invalid founder {path}: {e:?}"))?;
        founders.push(g);
    }
    let mut pool = Sequence(seed);
    let mut decision = Sequence(seed ^ 0x862fe);
    let mut archive = Archive::default();
    let mut selector = ContextSelector::new(&model, config)
        .map_err(|e| format!("invalid configuration: {e:?}"))?;
    let mut renders = 0;
    for _ in 0..32 {
        let mut short = Vec::new();
        for action in ACTIONS {
            let candidate = if retained {
                retained_proposal(
                    &archive,
                    &founders,
                    action,
                    &mut pool,
                    &Protection::default(),
                )
            } else {
                archive.propose(&founders, action, &mut pool, &Protection::default())
            };
            if let Ok(c) = candidate {
                short.push((action, c));
            }
        }
        if let Some(index) = selector.choose(&short, &archive, &mut decision) {
            renders += 1;
            let _ = archive.offer(short.swap_remove(index).1);
        }
    }
    if archive.bins.is_empty() {
        return Err("all candidates failed the hard gates".into());
    }
    save(out, &archive)?;
    println!(
        "rendered {renders} candidates, saved {} occupied bins",
        archive.bins.len()
    );
    Ok(())
}
fn main() -> Result<(), Error> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice(){
        [op,input] if op=="inspect"=>println!("observations={}",read_model(input)?.len()),
        [op,out] if op=="reset"=>save(out,&ContextPolicy::default())?,
        [op,input,out] if op=="export" || op=="rollback"=>save(out,&read_model(input)?)?,
        [op,input] if op=="delete"=>{read_model(input)?;fs::remove_file(input)?;}
        [op,model,conf,mode,seed,out,founders @ ..] if op=="discover"=>discover(read_model(model)?,serde_json::from_slice(&load(conf)?)?,mode,seed.parse()?,founders,out)?,
        _=>return Err("context_policy inspect MODEL | reset NEW_MODEL | export MODEL NEW_MODEL | rollback PRIOR_CHECKPOINT NEW_ACTIVE | delete MODEL | discover MODEL CONFIG pooled|founder-retention SEED NEW_ARCHIVE FOUNDER...".into())
    }
    Ok(())
}
