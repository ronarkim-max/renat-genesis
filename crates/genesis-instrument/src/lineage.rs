//! The factory v1 cross reconstructs its child from two immutable, versioned
//! JSON genomes. IDs are historical markers within this particular cross.
use genesis_core::ir::{compile, Edge, Genome, NodeId, Port};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub struct Lineage {
    pub donor_id: String,
    pub recipient_id: String,
    /// Node whose audio output supplies the graft.
    pub donor_root: NodeId,
    /// Original source removed from the recipient.
    pub replaced: NodeId,
    /// Donor node ID → child ID, including reused interfaces.
    pub mapping: BTreeMap<NodeId, NodeId>,
}

pub struct Child {
    pub genome: Genome,
    pub lineage: Lineage,
}

/// Copy the PM carrier and its complete dependency branch into the recipient's
/// excitation input. Pitch and neighbor are the explicit environment boundary.
/// Recompile the result to enforce types, port arity, budgets and acyclicity.
pub fn factory_cross(donor: &Genome, recipient: &Genome) -> Option<Child> {
    compile(donor).ok()?;
    compile(recipient).ok()?;
    if donor.id != "genesis.duet.fm.v1" || recipient.id != "genesis.duet.ring.v1" {
        return None;
    }
    let donor_root = 3;
    let replaced = 3;
    let mut mapping = BTreeMap::from([(1, 1), (9, 11)]);
    let mut required = BTreeSet::new();
    let mut pending = vec![donor_root];
    while let Some(id) = pending.pop() {
        if !mapping.contains_key(&id) && required.insert(id) {
            pending.extend(
                donor
                    .graph
                    .edges
                    .iter()
                    .filter(|edge| edge.to == id)
                    .map(|edge| edge.from),
            );
        }
    }
    let mut genome = recipient.clone();
    genome.id = "genesis.duet.ring-pm.v1".into();
    let mut next_id = genome.graph.nodes.iter().map(|node| node.id).max()?;
    for id in &required {
        let mut node = *donor.graph.nodes.iter().find(|node| node.id == *id)?;
        next_id = next_id.checked_add(1)?;
        node.id = next_id;
        genome.graph.nodes.push(node);
        mapping.insert(*id, next_id);
    }
    let child_root = *mapping.get(&donor_root)?;
    let replaced_node = genome.graph.nodes.iter().find(|node| node.id == replaced)?;
    if replaced_node.operator.output() != Port::Audio {
        return None;
    }
    // Redirect the replaced source's consumers; its incoming pitch edge is
    // removed with it. Remaining recipient IDs stay stable.
    genome.graph.nodes.retain(|node| node.id != replaced);
    genome.graph.edges.retain(|edge| edge.to != replaced);
    for edge in &mut genome.graph.edges {
        if edge.from == replaced {
            edge.from = child_root;
        }
    }
    for edge in donor
        .graph
        .edges
        .iter()
        .filter(|edge| required.contains(&edge.to))
    {
        genome.graph.edges.push(Edge {
            from: *mapping.get(&edge.from)?,
            to: *mapping.get(&edge.to)?,
            input: edge.input,
        });
    }
    compile(&genome).ok()?;
    Some(Child {
        genome,
        lineage: Lineage {
            donor_id: donor.id.clone(),
            recipient_id: recipient.id.clone(),
            donor_root,
            replaced,
            mapping,
        },
    })
}
