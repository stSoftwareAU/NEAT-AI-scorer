# Released core compaction dependency sync

Part of [NEAT-AI-core #780](https://github.com/stSoftwareAU/NEAT-AI-core/issues/780).

Move the scorer's shared dependency from core v0.27.8 to published v0.30.2,
locked to `ca0a73d326567799f5bf024bb17f68c9d7339ce4`, through the standard
family sync. The normal version script advances the scorer to v1.1.113.
Production scoring still evaluates the supplied creature; no compaction rule
or implicit graph rewrite is added.

The breaking-version gate was observed failing before its baseline was
acknowledged. The intervening core releases were reviewed: the scorer already
handles deprecated HYPOT variants, v0.29.0 changed version metadata, and the
v0.30 compaction changes affect the existing evidence helpers rather than
production scoring. The expected-version record documents this assessment.

The full local quality gate passed: 717 Bats checks, 682 Rust tests/doctests
with no failures or ignored tests, four Python experiment tests, dependency
audit, all-target/all-feature clippy, type checks, debug build, documentation
and the full release build with fat LTO. Existing compaction score-parity
cases passed against the released dependency. Separate saved public
production-size creatures and a synthetic corpus are scored with the new
binary to check the original, safe and aggressive candidates. This sync does
not claim a scoring speed improvement or close family migration acceptance.

## Published-candidate score check

Both debug and release scorers built against core v0.30.2 scored the saved
5,292-neuron, 87,096-edge public synthetic creature and its published-core candidates over
32 synthetic MSE records, with `--gpu off`:

| Creature | Score | Error |
| --- | ---: | ---: |
| Original | -14.375502682875526 | 15.374102922875526 |
| Safe | -14.375233601334582 | 15.37410236131852 |
| Aggressive | -14.375335800991945 | 15.374206900975835 |

Both candidate scores improve on the original. Score, error, complexity
penalty, record count, neuron/synapse counts and cost name are exactly equal
to the prior released-core scorer's results for the same inputs. These are
fixture-specific correctness results, not a universal scoring claim.
