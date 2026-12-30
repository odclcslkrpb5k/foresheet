# Reviews of the standard's tools

Nothing is adopted blindly (AD-7): read a tool before its commit is pinned in the Dockerfile, and
the whole change before the pin moves. One section per commit, newest first, each with three
fields: `From:` (the commit before it, or none), `Ran:` and `Found:`. A flaw is reported to the
standard and corrected there; the pin waits.

## a728383f56cc88fcdf2ea8ecab0b9dab1fb5ba5f

From: none
Ran: read the source of `panic-sites`, `prove-checks`, `rust-checks` and `support` as it is at 8eb1e4a, which differs from this commit in a README
only, 2026-12-30; their own tests mostly passed over; then this gate with each of its plants.
Found: no network use and no `unsafe`. They start git, cargo, grep and bash. They write and delete below `.cache` and write the two records,
`docs/panic-sites.txt` and `tools/test-floor.txt`. `prove-checks` runs what `tools/plants.sh` says in its copy of the tree, and ends the
process group that it started.
