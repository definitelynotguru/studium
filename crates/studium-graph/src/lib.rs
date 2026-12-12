#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use studium_core::{GraphEdge, ItemId};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct KnowledgeGraph {
    pub edges: Vec<GraphEdge>,
}

impl KnowledgeGraph {
    pub fn new(edges: Vec<GraphEdge>) -> Self {
        Self { edges }
    }

    pub fn neighborhood(&self, item_id: ItemId, depth: u8) -> BTreeMap<ItemId, u8> {
        let mut seen = BTreeMap::from([(item_id, 0)]);
        let mut frontier = BTreeSet::from([item_id]);
        for level in 1..=depth {
            let mut next = BTreeSet::new();
            for edge in &self.edges {
                for current in &frontier {
                    let candidate = if edge.source == *current {
                        Some(edge.target)
                    } else if edge.target == *current {
                        Some(edge.source)
                    } else {
                        None
                    };
                    if let Some(candidate) = candidate {
                        if !seen.contains_key(&candidate) {
                            seen.insert(candidate, level);
                            next.insert(candidate);
                        }
                    }
                }
            }
            frontier = next;
        }
        seen
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studium_core::{Provenance, RelationshipKind};

    #[test]
    fn neighborhood_assigns_depth() {
        let a = ItemId::new();
        let b = ItemId::new();
        let c = ItemId::new();
        let edge = |source, target| GraphEdge {
            source,
            target,
            kind: RelationshipKind::Cites,
            provenance: Provenance::User,
            confidence: 1.0,
            evidence: None,
        };
        let graph = KnowledgeGraph::new(vec![edge(a, b), edge(b, c)]);
        let neighborhood = graph.neighborhood(a, 2);
        assert_eq!(neighborhood[&a], 0);
        assert_eq!(neighborhood[&b], 1);
        assert_eq!(neighborhood[&c], 2);
    }
}
