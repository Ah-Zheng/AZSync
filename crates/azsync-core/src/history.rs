//! Deterministic validation and parent-first ordering. No clocks or I/O.
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, PartialEq)]
pub enum Invalid {
    MissingParent,
    CrossRecord,
    DuplicateParent,
    Cycle,
}

#[derive(Debug, Default)]
pub struct Plan {
    pub order: Vec<String>,
    pub heads: BTreeMap<String, BTreeSet<String>>,
}

pub fn plan<'a>(nodes: &BTreeMap<&'a str, (&'a str, &'a [String])>) -> Result<Plan, Invalid> {
    let mut children = BTreeMap::<&str, Vec<&str>>::new();
    let mut remaining = BTreeMap::new();
    let mut ready = BTreeSet::new();
    for (&id, &(record, parents)) in nodes {
        let mut unique = BTreeSet::new();
        for parent in parents {
            if !unique.insert(parent) { return Err(Invalid::DuplicateParent); }
            let &(source, _) = nodes.get(parent.as_str()).ok_or(Invalid::MissingParent)?;
            if source != record { return Err(Invalid::CrossRecord); }
            children.entry(parent).or_default().push(id);
        }
        remaining.insert(id, parents.len());
        if parents.is_empty() { ready.insert(id); }
    }
    let mut result = Plan::default();
    while let Some(id) = ready.pop_first() {
        result.order.push(id.to_owned());
        if let Some(next) = children.get(id) {
            for child in next {
                let count = remaining.get_mut(child).unwrap();
                *count -= 1;
                if *count == 0 { ready.insert(*child); }
            }
        } else {
            result.heads.entry(nodes[id].0.to_owned()).or_default().insert(id.to_owned());
        }
    }
    if result.order.len() != nodes.len() { return Err(Invalid::Cycle); }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_incomplete_or_invalid_edges() {
        let a = vec!["a".to_owned()];
        let twice = vec!["a".to_owned(); 2];
        let mut graph: BTreeMap<&str, (&str, &[String])> = BTreeMap::new();
        graph.insert("b", ("x", &a));
        assert_eq!(plan(&graph).unwrap_err(), Invalid::MissingParent);
        graph.insert("a", ("y", &[]));
        assert_eq!(plan(&graph).unwrap_err(), Invalid::CrossRecord);
        graph.insert("a", ("x", &a));
        assert_eq!(plan(&graph).unwrap_err(), Invalid::Cycle);
        graph.insert("a", ("x", &[]));
        graph.insert("b", ("x", &twice));
        assert_eq!(plan(&graph).unwrap_err(), Invalid::DuplicateParent);
    }
}
