# Upstream test parity

Record the KiCad revision, upstream file and case, local test, and assertion coverage.
Mark cases as equivalent, partial, missing, blocked, or out of scope. Use pending review
until the assertions have been compared. A shared fixture establishes input provenance.
An equivalent case checks the same relevant behavior and expected result.

## Gate 1 starting inventory

Upstream revision `0feeca2a80`, under `qa/tests/eeschema/`. All six rows are pending
assertion review. The listed Rust coverage is a candidate for comparison.

| Upstream file and case | Local candidate or next check |
| --- | --- |
| `test_update_items_connectivity.cpp::SymbolConnectivityLinksPins` | Compare native pin adjacency assertions to the connected-items cache tests. |
| `test_update_items_connectivity.cpp::GenericItemConnectivity` | Compare native generic item adjacency assertions to the cache tests by item kind. |
| `test_issue23058_jumper_pin_groups.cpp::JumperPinGroupOutOfBounds` | Find or port the mixed valid and out-of-bounds group recalculation case. |
| `test_issue23058_jumper_pin_groups.cpp::JumperPinGroupAllInvalid` | Find or port the all-invalid group recalculation case. |
| `test_issue23058_jumper_pin_groups.cpp::JumperPinGroupValidPins` | Compare `collect_connection_components_links_jumper_pin_groups` and the direct adjacency assertions to the upstream result. |
| `test_issue23058_jumper_pin_groups.cpp::Issue23058FileLoad` | Check whether Ki2 loads and recalculates the exact upstream fixture. |
