//! Privacy-preserving grouping of access-log subjects.

use ikigai_core::{Grammar, Iri, Kernel, UriTemplate};

/// The catalog is sampled on each report, so dynamically rebound endpoints are seen.
/// Only patterns whose fixed text is known to come from code can be displayed.
struct Groups(Vec<UriTemplate>);

impl Groups {
    fn from_kernel(kernel: &Kernel) -> Self {
        Self::from_patterns(
            kernel
                .entries()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|e| e.origin.is_none().then_some(e.pattern)),
        )
    }

    fn from_patterns(patterns: impl IntoIterator<Item = String>) -> Self {
        let mut templates: Vec<_> = patterns
            .into_iter()
            .filter(|p| safe_pattern(p))
            .filter_map(|p| UriTemplate::parse(p).ok())
            .collect();
        templates.sort_by(|a, b| {
            fixed_len(b)
                .cmp(&fixed_len(a))
                .then_with(|| a.source().cmp(b.source()))
        });
        templates.dedup_by(|a, b| a.source() == b.source());
        Self(templates)
    }

    fn group(&self, name: &str) -> Option<&str> {
        let iri = Iri::parse(name).ok()?;
        self.0
            .iter()
            .find(|t| t.match_iri(&iri).is_some())
            .map(UriTemplate::source)
    }
}

fn fixed_len(t: &UriTemplate) -> usize {
    t.source().len() - t.variables().map(|v| v.len() + 2).sum::<usize>()
}

// Ledger grammars and dispatch are built from constants in their respective modules.
// Configured roots, scripts, aliases and mounted peers are deliberately not trusted.
fn safe_pattern(p: &str) -> bool {
    if p.starts_with("urn:iki:ledger:{ledger}:") {
        return p.split('{').skip(1).all(|part| {
            part.split_once('}').is_some_and(|(v, _)| {
                matches!(v, "ledger" | "id" | "name" | "value" | "key" | "part")
            })
        });
    }
    matches!(
        p,
        "urn:iki:gonk:dispatch:{ledger}"
            | "urn:iki:gonk:dispatch:{ledger}:item:{id}"
            | "urn:iki:gonk:fragment:queue-depth"
            | "urn:iki:ledger:next"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_by_the_most_specific_catalog_template_without_values() {
        let groups = Groups::from_patterns(
            [
                "urn:iki:gonk:dispatch:{ledger}",
                "urn:iki:gonk:dispatch:{ledger}:item:{id}",
                "urn:iki:ledger:{ledger}:next",
                "urn:repo:secret-root:object:{id}",
                "urn:iki:gonk:fragment:queue-depth",
            ]
            .into_iter()
            .map(str::to_owned),
        );
        assert_eq!(
            groups.group("urn:iki:gonk:dispatch:secret-ledger:item:42"),
            Some("urn:iki:gonk:dispatch:{ledger}:item:{id}")
        );
        assert_eq!(
            groups.group("urn:iki:ledger:secret-ledger:next"),
            Some("urn:iki:ledger:{ledger}:next")
        );
        assert_eq!(groups.group("urn:repo:secret-root:object:42"), None);
        assert_eq!(
            groups.group("urn:iki:gonk:fragment:queue-depth"),
            Some("urn:iki:gonk:fragment:queue-depth")
        );
    }
}
