//! Pure client routing-table invariants ([`INV-VERB-03`]; [`INV-CMD-14`]).

use super::*;
use crate::shell::slash_catalog::ServerBuiltin;

#[test]
fn no_spelling_is_routed_twice() {
    let mut owner: std::collections::BTreeMap<&'static str, &'static str> =
        std::collections::BTreeMap::new();
    for route in ROUTES {
        for spelling in route.spellings {
            if let Some(previous) = owner.insert(spelling, route.canonical()) {
                panic!(
                    "[INV-VERB-03]: `{spelling}` is claimed by both `{previous}` and `{}`",
                    route.canonical()
                );
            }
        }
    }
}

#[test]
fn every_route_declares_a_spelling() {
    for route in ROUTES {
        assert!(
            !route.spellings.is_empty(),
            "[INV-VERB-03]: a route with no spelling can never match"
        );
        assert_eq!(
            route.canonical(),
            route.spellings[0],
            "`canonical()` must be the first spelling, not a separate field"
        );
        assert!(
            route.canonical().starts_with('/'),
            "[INV-VERB-03]: `{}` is not spelled as a slash command",
            route.canonical()
        );
    }
}

#[test]
fn retired_spellings_never_shadow_live_server_builtins() {
    for route in ROUTES {
        let RouteSource::Retired { .. } = route.source else {
            continue;
        };
        for spelling in route.spellings {
            assert!(
                ServerBuiltin::from_slash(spelling).is_none(),
                "retired route `{spelling}` must not shadow a live server builtin"
            );
        }
    }
}
