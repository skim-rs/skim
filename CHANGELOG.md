# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [6.1.2] - 2027-01-02

### 🐛 Bug Fixes

- *(tui)* Align tabs on every line of a multi-line header (#1278)

### New Contributors
* @amalsaidov made their first contribution in [#1278](https://github.com/skim-rs/skim/pull/1278)

## [6.1.1] - 2027-01-01

### 🐛 Bug Fixes

- *(matcher)* Match `$` at the end of an --nth field (#1274)
- *(matcher)* Use char indices for rank offsets in exact and regex engines (#1273)

### New Contributors
* @harmless-bot made their first contribution in [#1273](https://github.com/skim-rs/skim/pull/1273)

## [6.1.0] - 2027-01-01

### 🚀 Features

- *(shell)* Add key bindings for nushell (#1267)

### 🐛 Bug Fixes

- *(binds)* Treat \+ in execute commands as escaped, like sh (#1268)
- *(matcher)* Respect --nth with --normalize (#1270)
- *(options)* Decode --delimiter escapes only once (#1272)

### New Contributors
* @buihdk made their first contribution in [#1270](https://github.com/skim-rs/skim/pull/1270)
* @mansur-akhmadi made their first contribution in [#1267](https://github.com/skim-rs/skim/pull/1267)
* @baimocn made their first contribution in [#1268](https://github.com/skim-rs/skim/pull/1268)

## [6.0.1] - 2026-12-30

### 🐛 Bug Fixes

- *(matcher)* Keep the match position when a query has an inverse term (#1265)

### New Contributors
* @PettingFishV made their first contribution in [#1265](https://github.com/skim-rs/skim/pull/1265)

## [6.0.0] - 2026-12-30

**This is a breaking release for both CLI and library**, see [MIGRATING.md](./MIGRATING.md) for migrating tips

This release brings **huge** performance improvements to matching speed with a lower memory footprint by using a faster path for items that aren't visible on screen. Skim is now faster than fzf while using less memory in almost every benchmark we have, getting skim's **typo-resistant** matching close to, and sometimes faster, than fzf's speed.

v6 also brings improvements across the board with better compatibility with fzf flags, templating and `execute()`. We now export `nix` packages.

The binary size got reduced, at the cost of **disabling `frizbee` and image support by default**. This is a choice, and it might not be the right one. Don't hesitate to open an issue if you want one or both restored, at the cost of a larger binary.

### 🚀 Features

- Export information as env vars to children commands (preview and interactive) (#1200)
- [**breaking**] Rainbow matches (#1227)
- Add nix packages (#1235)
- Add more fzf flags (#1240)
- [**breaking**] Carry metadata around events to validate them at dispatch time (#1247)
- Use a stronger parser for better templating compat with fzf (#1260)

### 🐛 Bug Fixes

- Multiline+wrapping breaks highlight-line and tabstop
- [**breaking**] Restore no-op flags margin, no-clear and no-clear-start (#1220)
- Ensure that the user connecting to the listening socket is the sa… (#1224)
- *(ci)* Run Nix shell tests with interactive Bash and gate PRs (#1248)
- *(windows)* Replace the pipe instance when a listener connect fails (#1252)
- Keep the selection across reloads with --no-clear-if-empty (#1249)
- *(listen)* Check that the listener belongs to the current user in --remote (#1251)
- Another batch of fixes before release (#1254)
- Fold ø, ł, đ, ß and other letters without a decomposition in --normalize (#1256)
- Exit quietly when the output reader closes the pipe (#1255)
- *(tui)* Keep ANSI colors and match highlights on all lines of multiline items (#1253)
- Keep braces that are not placeholders in commands (#1259)
- *(fuzzy)* Preserve absolute start_idx in SkimMatcherV2::simple_match (#1263)
- *(tui)* Use UTF-8 byte offsets in Input word navigation and deletion (#1264)

### 📚 Documentation

- Add nix packages to the README (#1237)
- Add migration guide
- Remove BREAKING_CHANGES.md
- Create FUNDING.yml

### ⚡ Performance

- [**breaking**] Highlight only visible items and swap whole item list atomically (#1226)
- A lot of improvements (#1238)

### 🤖 CI

- Use github's token for git-cliff's changelog generation

### ⚙️ Miscellaneous Tasks

- [**breaking**] Cleanup and lint everything. Removes sk-tmux (#1223)
- [**breaking**] Make frizbee and image optional (#1232)
- *(ci)* Make public API check run only on PRs and run it against the target branch (#1234)
- Update demo (#1236)
- Add projections from github-next (#1241)
- *(ci)* Move fuzzing to a nightly run (#1242)
- *(ci)* Remove rustfmt from the matrix
- Strengthen tests (#1243)
- Fix clippy warning rust 1.101 (#1258)

### New Contributors
* @wndi1130-dot made their first contribution in [#1264](https://github.com/skim-rs/skim/pull/1264)
* @Claniel made their first contribution in [#1259](https://github.com/skim-rs/skim/pull/1259)
* @lairez made their first contribution in [#1253](https://github.com/skim-rs/skim/pull/1253)
* @PohpeDJH made their first contribution
* @felipe1fan made their first contribution in [#1256](https://github.com/skim-rs/skim/pull/1256)

## [Unreleased]

### Breaking Changes

- Make `SkimWidget` crate-private. Downstream code can no longer import or implement this internal trait, or call its methods.
- Parse command placeholders like fzf:
  - A backslash before a placeholder keeps it as is: `\{1..10}` expands to `{1..10}`
  - Fields are trimmed in commands (but not in `--output-format`). Use `{s1}` to keep the whitespace
  - Ranges that fzf rejects (`{0}`, `{0..5}`, `{1-2}`, `{-1..2}`) are not changed
  - `{n}` and `{+...}` expand to an empty argument when there is no item, and `{+n}` is not quoted
  - `{1,3}` and other new placeholders (see below) are expanded, also where the shell would expand the braces
- `{+:a:b}` uses `a:b` as the separator, not `b`

### 🚀 Features

- Add fzf placeholders: `{1,3}` (several fields), `{q:1}` (fields of the query), `{*}` (all matched items) and `{r}` (no quotes)

### 🐛 Bug Fixes

- `{+FIELD}` expands to the current item when nothing is selected
- Accept more than one `{+...}` placeholder, and separators such as `{+:,}`, in `--bind` commands without parentheses
- Keep the closing parentheses of `--bind` commands, e.g. `execute:echo $(date)`
- Ignore quoted `+` and parentheses when splitting `--bind` action chains, e.g. `execute:printf '('+up`

## [5.9.0] - 2026-10-27

### 🚀 Features

- Add separator flag (#1208)

### 🐛 Bug Fixes

- Properly clear the inline frame even if a resize is not necessary (#1212)

## [5.8.0] - 2026-10-20

### 🚀 Features

- *(lib)* Add preview streaming (#1188)
- Use `--popup-name` to name popup panes (#1203)

### 🐛 Bug Fixes

- *(fzy)* Keep the best first-character match when computing indices (#1198)
- *(fzy)* Make highlighted indices follow the scored path (#1202)
- Quote args on windows too (#1205)

### 📚 Documentation

- Add link to a live browser demo (#1204)

### New Contributors
* @kooler made their first contribution in [#1204](https://github.com/skim-rs/skim/pull/1204)
* @ybai08 made their first contribution in [#1202](https://github.com/skim-rs/skim/pull/1202)

## [5.7.4] - 2026-10-04

### 🐛 Bug Fixes

- Make min-query-length control interactive command runs (#1191)

### 📚 Documentation

- *(readme)* Document inverse prefix match (`!^`) (#1189)

### New Contributors
* @cohei made their first contribution in [#1189](https://github.com/skim-rs/skim/pull/1189)

## [5.7.3] - 2026-10-02

### 🐛 Bug Fixes

- *(tui)* Stop the scrollbar thumb inheriting the row's modifiers (#1183)
- Merge repeated --color options (#1185)

### New Contributors
* @kvnxiao made their first contribution in [#1185](https://github.com/skim-rs/skim/pull/1185)

## [5.7.2] - 2026-09-27

### 🐛 Bug Fixes

- *(lib)* Make run_items close the channel before starting the TUI

## [5.7.1] - 2026-09-21

### 🐛 Bug Fixes

- Smart case detection treated special chars as uppercase (#1180)

### 📚 Documentation

- Fix some typos (#1177)

### New Contributors
* @ErikKarlgren made their first contribution in [#1177](https://github.com/skim-rs/skim/pull/1177)

## [5.7.0] - 2026-09-08

### 🐛 Bug Fixes

- Stream preview command instead of waiting for completion (#1176)

### 📚 Documentation

- Update benchmarks

### 🤖 CI

- Lock everything to make sure dependencies match (#1170)

### ⚙️ Miscellaneous Tasks

- Nitpicks after multithreading review (#1172)

## [5.6.7] - 2026-09-04

### 🐛 Bug Fixes

- Make min-height work again (#1168)

### ⚙️ Miscellaneous Tasks

- Update dependencies after tinyvec breakage

## [5.6.6] - 2026-08-22

### 🐛 Bug Fixes

- *(matcher)* An inverse query only checks the first --nth field (#1159)
- Do not feed items through a fifo in zsh completions (#1164)
- *(filter)* --filter hangs when the query is below --min-query-length (#1158)
- Path_name_offset returns bytes while Rank::begin is a char index (#1160)

### 🤖 CI

- Automatically update PRs on pushes to master
- Fix auto update branch

### ⚙️ Miscellaneous Tasks

- Clippy & fmt after cargo update

## [5.6.5] - 2026-08-16

### 🐛 Bug Fixes

- Add allow_hyphen_values to --with-nth (#1156)
- *(field)* An out-of-range field index silently matches field 1 (#1155)

### New Contributors
* @VXNCXNX made their first contribution in [#1155](https://github.com/skim-rs/skim/pull/1155)

## [5.6.4] - 2026-08-10

### 🐛 Bug Fixes

- *(image)* Detect picker from tty to support protocol detection with piped input
- Platform-dependant timevals
- Different suseconds and time per platform
- Avoid truncation by casting up instead of down

## [5.6.3] - 2026-08-07

### 🐛 Bug Fixes

- Advance the input cursor by byte length in insert_str (#1151)

### New Contributors
* @vimsucks made their first contribution in [#1151](https://github.com/skim-rs/skim/pull/1151)

## [5.6.2] - 2026-08-07

### 🐛 Bug Fixes

- Assymetry in char_equal causing panic with some unicode characters
- Reorder batches in `--tac` mode (#1150)
- Match double-width roman characters (closes #1149)

### 📚 Documentation

- Preview command runs with sh/cmd, not SHELL

## [5.6.1] - 2026-07-27

### 🤖 CI

- Do not fail release on public API breakage

## [5.6.0] - 2026-07-26

### 🚀 Features

- Add the `set-cmd` action to change interactive mode command from bindings (#1142)

### 🐛 Bug Fixes

- *(examples)* Gate malloc_trim to gcc in the multiple_runs example

### 📚 Documentation

- Readd default keybindings to the manpage as an auto-generated separate subsection

### 🧪 Testing

- Replace tmux e2e harness with cross-platform Zellij harness (#1139)

### 🤖 CI

- Make coverage non-blocking to avoid issues with nightly rust

## [5.5.0] - 2026-07-23

### 🚀 Features

- Add double-click as a bindable trigger (#1134)

### 🐛 Bug Fixes

- Do not panic on push/pop keyboard enhancement flags failure

## [5.4.0] - 2026-07-21

### 🚀 Features

- Allow binding actions & more events (#1125)

### 🐛 Bug Fixes

- Allow execute actions to run interactive commands (#1132)

### 📚 Documentation

- Update coverage url

### 🤖 CI

- Publish apt repo
- Actually push apt

## [5.3.2] - 2026-07-20

### 🤖 CI

- Publish .deb, .rpm and winget packages on release (#1129)

## [5.3.1] - 2026-07-19

### 🐛 Bug Fixes

- Ignore KeyEventState (#1127)

## [5.3.0] - 2026-07-19

### 🚀 Features

- Add 'left' and `right` info display modes (#1120)
- Add `--hide-nth` to hide fields from display but keep them searchable (#1122)
- Add bind and unbind actions (#1121)

### 🐛 Bug Fixes

- Kitty keyboard protocol

### 🤖 CI

- Add public-api check (#1124)

## [5.2.0] - 2026-07-17

### 🚀 Features

- Collapsed borders by default and `--border-no-collapse` flag (#1117)
- Reduce binary size by removing uncommon image formats and color_eyre (#1118)

## [5.1.4] - 2026-07-17

### 🐛 Bug Fixes

- Preserve input order with --no-sort (#1115)

### New Contributors
* @juneboku made their first contribution in [#1115](https://github.com/skim-rs/skim/pull/1115)

## [5.1.3] - 2026-07-16

### 🐛 Bug Fixes

- Manually resize the Tui when not in fullscreen mode

### 🤖 CI

- Fix fixed viewport resize test in non-interactive env (#1114)

### ⚙️ Miscellaneous Tasks

- Fix CHANGELOG duplication

## [5.1.2] - 2026-07-16

### 🤖 CI

- Add Release PR workflow
- Update app-id to client-id
- Add changelog as job output

## [5.1.1] - 2026-07-16

### 🐛 Bug Fixes

- Handle deprecated --expect flag in sk 4.x vim plugin (#1057)

### New Contributors
* @antiagainst made their first contribution in [#1057](https://github.com/skim-rs/skim/pull/1057)

## [5.1.0] - 2026-07-09

### 🚀 Features

- Bump frizbee to 0.10.0, thread local matcher (#1105)
- Add cargo-fuzz targets for hand-rolled text parsers (#1106)

### 🐛 Bug Fixes

- Less restrictive max pattern in ari matcher
- Unknown border values fallback to plain (closes #1107)

### 🧪 Testing

- Fix arinae max pat len test after constant update

### New Contributors
* @saghen made their first contribution in [#1105](https://github.com/skim-rs/skim/pull/1105)

## [5.0.0] - 2026-07-02

**Note:** this release is not breaking for CLI users or library users who used the default features.

A lot has happened since skim v4, and this is a good opportunity for a quick recap :

 - *Windows support* has been available for quite a while now, and a lot of work has been put into making skim as cross-platform as possible, with almost the same test coverage on Windows than Unix(-likes).
 - *Image support in preview* is easily achievable through the `--image` flag, using whatever we detect is available (kitty image protocol, sixel or a unicode half-blocks fallback)
 - *Zellij support* was added and grouped with tmux under the `--popup` flag
 - *Multiline items* can be rendered for more complex interfaces
 - *Various performance improvements* allow us to slowly but steadily keep gaining performance across our benchmarks

Check the changelog for more details !

### 🚀 Features

- [**breaking**] Feature-gate listen and image to allow opting out (#1103)

## [4.10.0] - 2026-06-28

### 🚀 Features

- *(theme)* Add a themeable scrollbar color for the item list (#1101)

### 🧪 Testing

- Improve coverage on matchers & algos (#1100)

### New Contributors
* @max-sixty made their first contribution in [#1101](https://github.com/skim-rs/skim/pull/1101)

## [4.9.0] - 2026-06-25

### 🚀 Features

- *(ci)* Upload coverage report to pages for easier browsing (#1096)

### 🐛 Bug Fixes

- Refresh preview after mouse selection (#1095)

### 🧪 Testing

- Add unit tests for the shell & manpage generators (#1098)
- Improve coverage to 90% (#1099)

### ⚙️ Miscellaneous Tasks

- *(ci)* Use github's coverage (#1094)

### New Contributors
* @wang-borong made their first contribution in [#1095](https://github.com/skim-rs/skim/pull/1095)

## [4.8.0] - 2026-06-17

### 🚀 Features

- Add image preview support & preview spinner while loading (#1081)

### 🐛 Bug Fixes

- Multiline popup cmd misread (#1088)
- Tmux sigpipe (#1090)

### 📚 Documentation

- Update ARCHITECTURE.md

### ⚡ Performance

- Optimize --tac pipeline (#1089)

### ⚙️ Miscellaneous Tasks

- Add msrv checks (#1083)
- Add image tests & examples
- Format imports

## [4.7.0] - 2026-05-21

### 🚀 Features

- Add `--disable-pattern` option to selectively disable items (#1077)

### 🐛 Bug Fixes

- *(ari)* Tweak previous char bonuses

### ⚙️ Miscellaneous Tasks

- Crate-level lints

## [4.6.3] - 2026-05-20

### 🐛 Bug Fixes

- Re-enable `--no-mouse` (#1074)
- Item matching mismatching (closes #1071) (#1073)

### ⚙️ Miscellaneous Tasks

- *(ci)* Readd PR check (#1068)

## [4.6.2] - 2026-05-02

### 🐛 Bug Fixes

- *(windows)* Use 1-based cursor position (closes #1065)

## [4.6.1] - 2026-04-26

### 🐛 Bug Fixes

- *(windows)* Raw_arg to avoid escape issue (#1061)
- Do not truncate display when longer than text (#1064)

### ⚙️ Miscellaneous Tasks

- Delete dangerous (and not that useful) PR action in favor of a just recipe
- Frizbee as a feature and remove quotes from output-format (#1062)

## [4.6.0] - 2026-04-14

### 🚀 Features

- Allow negative sizes (closes #1040) (#1043)
- Add border none (closes #1041) (#1044)
- Add more info variants (closes #1042) (#1048)

### 🐛 Bug Fixes

- Theme not being set with multiple values (#1049)
- Ignore missing files for ssh completion (closes #1054)
- Remove breaking change introduced with 7375d30b

### ⚙️ Miscellaneous Tasks

- Unpin wide-used dependencies (closes #1050)

### New Contributors
* @leaty made their first contribution in [#1049](https://github.com/skim-rs/skim/pull/1049)

## [4.5.1] - 2026-04-07

### 🐛 Bug Fixes

- Show popup border unless --no-border (closes #1032)

### 📚 Documentation

- Add bench graphs [skip ci]

### ⚙️ Miscellaneous Tasks

- *(ci/deps)* Bump codecov/codecov-action from 5 to 6 (#1035)
- *(ci/deps)* Bump actions/create-github-app-token from 1 to 3 (#1034)
- *(ci/deps)* Bump actions/checkout from 4 to 6 (#1033)

## [4.5.0] - 2026-04-07

### 🚀 Features

- Rename tmux -> popup and add zellij (#1027)
- Better performance on small datasets

### ⚙️ Miscellaneous Tasks

- Deps: Only use frizbee on x86_64 and aarch64 (#1028)

### New Contributors
* @Xeonacid made their first contribution in [#1028](https://github.com/skim-rs/skim/pull/1028)

## [4.4.0] - 2026-04-02

### 🚀 Features

- Add scrollbar

### ⚙️ Miscellaneous Tasks

- Better CI caching (#1026)

## [4.3.0] - 2026-03-31

### 🚀 Features

- Improve matcher & reader performance (#1020)

## [4.2.0] - 2026-03-30

### 🚀 Features

- Add multiline item rendering (#999)

## [4.1.0] - 2026-03-29

This release brings initial windows support !

Please open an issue or even a PR with any bug or potential improvements you may spot.

### 🚀 Features

- Windows support (#1010)

### 🐛 Bug Fixes

- Broken pipe in bash alt-c (closes #1018)
- Trim whitespace in zsh hist widget (closes #1019)

### ⚙️ Miscellaneous Tasks

- Refactor engine building
- Minor perf

## [4.0.1] - 2026-03-28

### 🐛 Bug Fixes

- *(keybindings)* Make sure we use the correct filtering fields

### 📚 Documentation

- Add benchmarks to README.md [skip ci]

### ⚙️ Miscellaneous Tasks

- Clippy pedantic
- Correct typos in code, comments and documentation (#1002)
- Add sonar analysis (#1009)
- *(ci)* Add sonar directly to test workflow
- Set rust msrv (closes #1017)
- Remove sonar

### New Contributors
* @dwgrth made their first contribution in [#1016](https://github.com/skim-rs/skim/pull/1016)
* @dexzh made their first contribution in [#1002](https://github.com/skim-rs/skim/pull/1002)

## [4.0.0] - 2026-03-10

### Changes

`sk` is now beating `fzf` in interactive matching for time, peak memory usage and CPU usage ! See the benchmarks below for details, including a brief explanation of the benchmark itself.

This release brings multiple breaking changes, please read the following if you have doubts about the update.

#### Default to the Arinae matcher

The biggest change of them all is that the default algorithm is now `Arinae`, skim's latest and most performant algorithm, featuring typo-resistance. If you want to keep using `SkimV2`, pass `--algo skim_v2` and please take the time to open an issue explaining why if possible.
This also makes the `--scheme` option available to the default matcher, allowing for more refined matching scenarii.

#### Default to non-typo resistant

Typo-resistant behavior is now disable by default, add `--typos` to your skim invocation or `SKIM_DEFAULT_OPTIONS` to get it back. Unless you were using the `frizbee`, `fzy` or `arinae` matcher, this should not impact you.

#### Removal of the `skim_v1` algorithm

The `SkimV1` algorithm, skim's initial algorithm, has been deprecated for years now, and it has now been removed.

#### SkimItem index (library only)

`SkimItem::get_index` and `SkimItem::set_index` are gone, and all index handling is now done internally.

### Benchmarks

This benchmarks runs the interactive interface in a tmux session, and waits for the UI to stabilize.
It uses a 10 million path-like ASCII items input file, and the query `test`.

```
=== Results: sk v4.0.0 [baseline] ===
Completed runs: 50 / 50
Average items matched: 2895782 / 10000000  (min: 2895782, max: 2895782)
Average time: 3.827s  (min: 3.576s, max: 4.090s)
Average items/second: 2615767  (min: 2445033, max: 2796365)
Average peak memory usage: 1589.2 MB  (min: 1518.6 MB, max: 1661.2 MB)
Average peak CPU usage: 528.9%  (min: 457.0%, max: 740.0%)

=== Results: sk v3.7.0 ===
Completed runs: 50 / 50
Average items matched: 2895782 / 10000000  (min: 2895782, max: 2895782) +0.0%
Average time: 3.930s  (min: 3.565s, max: 4.226s)  +2.7%
Average items/second: 2548674  (min: 2366263, max: 2804816)  -2.6%
Average peak memory usage: 1618.8 MB  (min: 1539.1 MB, max: 1680.6 MB) +1.9%
Average peak CPU usage: 696.8%  (min: 608.0%, max: 875.0%)  +31.7%

=== Results: fzf 0.70.0 ===
Completed runs: 50 / 50
Average items matched: 2895782 / 10000000  (min: 2895782, max: 2895782) +0.0%
Average time: 5.421s  (min: 4.814s, max: 6.111s)  +41.7%
Average items/second: 1848269  (min: 1636444, max: 2077385)  -29.3%
Average peak memory usage: 2015.3 MB  (min: 1860.7 MB, max: 2173.9 MB) +26.8%
Average peak CPU usage: 1301.1%  (min: 1229.0%, max: 1431.0%)  +146.0%

=== Comparison Summary (vs baseline: sk v4.0.0) ===
Binary      Avg time     Δ time  Avg rate     Δ rate
------------------------------------------------------------------------------
sk v4.0.0   3.827s    baseline   2615767     baseline
sk v3.7.0   3.930s      +2.7%    2548674      -2.6%
fzf 0.70.0  5.421s     +41.7%    1848269     -29.3%
```

### 🚀 Features

- [**breaking**] Internally compute indexes at match time (removes get/set_index) (#1001)
- [**breaking**] Use Arinae as default algorithm

### ⚙️ Miscellaneous Tasks

- [**breaking**] Default to disabled typos
- Use python for bench script for comparison

## [3.7.0] - 2026-03-08

This adds a new library API: `Skim::run_items`. Using this, you don't need to send the items, the library handles it for you.

Instead of writing this:

```rust
use skim::prelude::*;
let (rx, tx) = unbounded();

// We need MySkimItem to override the set_index/get_index methods
struct MySkimItem {
    value: String,
    index: usize
}

impl SkimItem for MySkimItem {
    // Implement the default members
}

tx.send(MySkimItem { value: String::from("foo"), index: 0 });
tx.send(MySkimItem { value: String::from("bar"), index: 1 });

let res = Skim::run_with(options, Some(rx));
```

You can simply write this:
```rust
use skim::prelude::*;

let res = Skim::run_with(options, ["foo", "bar"]);
```

It will automatically convert any iterator of <impl SkimItem> by adding an `index` field and then send it, before running skim.

### 🚀 Features

- Add `scheme` for better filepath matching in Arinae
- Add Skim::run_items API

### 🐛 Bug Fixes

- Use sum of scores in And engine
- Correctly init rank for and engine

### ⚙️ Miscellaneous Tasks

- Add gungraun benchmark
- Review snapshots

## [3.6.2] - 2026-03-04

### ⚙️ Miscellaneous Tasks

- Refactor app layout computations to take them out of the hot loop (#996)
- Allow using flag or env vars for both log level and file

## [3.6.1] - 2026-03-03

### ⚙️ Miscellaneous Tasks

- Switch allocator to mimalloc for ~20% perf in some cases
- Add bench plot scripts

## [3.6.0] - 2026-03-02

This version adds the Arinae algorithm as an option.

Arinae is designed to become skim's default algorithm in the future.

Technically, it uses Smith-Waterman and a modified Levenshtein distance with affine gaps for scoring, as well as multiple optimizations (the main ones being a loose prefilter and checks for early dismissal of paths that cannot lead to the best match). It also forbids typos on the first char of the query.

In practice, it should feel close to FZY's scoring with typos disabled, but with a more natural behavior regarding typos as Frizbee or other algorithms.

These other algorithms usually work by allowing a set number of typos using 3D matrices for computations, the max-typos value being set based on the length of the query. In practice, that meant that tes will match exactly, but test will allow one typo, meaning that typing a single character will change the filtered items completely. This algorithm will instead penalize typos, not block them completely.

This algorithm does not aim to revolution anything, but it aims at making typo-resistant fuzzy matching feel more like an actual alternative to the current options (namely FZF and FZY), while maintaining per-item performance at least as good as the current algorithms.

### 🚀 Features

- Merge ranks in AndOr engine matcher
- Add Arinae algorithm (#990)
- *(shell)* Colored history widgets & remove perl completely (#994)

### 🐛 Bug Fixes

- Make sure we drop Skim before returning the output

### 💼 Other

- Drop flake-utils, add formatter (#992)

### New Contributors
* @faukah made their first contribution in [#992](https://github.com/skim-rs/skim/pull/992)

## [3.5.0] - 2026-02-22

### 🚀 Features

- Add fzy matcher and `--typos`/`--no-typos` flag (#987)

### 🐛 Bug Fixes

- Correctly bind uppercase keys
- More precision on AndOr matches (closes #526)
- Respect the and & or priority

### ⚙️ Miscellaneous Tasks

- *(dep)* Remove unused dependency 'beef' (#986)
- *(dep)* Frizbee 0.8.1 (#985)
- Add partial bench to measure the time it takes to setup skim
- Pin dependencies to the latest exact version

### New Contributors
* @bitfehler made their first contribution in [#985](https://github.com/skim-rs/skim/pull/985)
* @Sisyphus1813 made their first contribution in [#983](https://github.com/skim-rs/skim/pull/983)

## [3.4.0] - 2026-02-19

### 🚀 Features

- Allow setting delimiters in `+` expansions (closes #935)
- Add set-header action (closes #768)
- Add `--print-current`, `--output-format` (closes #981)
- Add --ellipsis option
- Back to stable rust (#980)

### 🐛 Bug Fixes

- *(ci)* Do not run benches

### 💼 Other

- Add filter

### 📚 Documentation

- Benchmarks

### ⚙️ Miscellaneous Tasks

- Add rust benchmark

## [3.3.0] - 2026-02-18

### 🚀 Features

- Use a separate thread pool for Matcher runs (#961)
- Event-driven re-render (#949)
- Allow run_with to be run within a tokio runtime (#979)

### 🐛 Bug Fixes

- Possible None unwrap if ansi enabled but not in item

### ⚙️ Miscellaneous Tasks

- Unify filter mode & squeeze more perf (#974)
- Refactor Skim into its own file

### New Contributors
* @figsoda made their first contribution in [#979](https://github.com/skim-rs/skim/pull/979)

## [3.2.0] - 2026-02-13

### 🚀 Features

- Further reduce DefaultSkimItem size (#967)

### ⚙️ Miscellaneous Tasks

- Enhance PR template [skip ci]

## [3.1.1] - 2026-02-13

### 🐛 Bug Fixes

- Republish crate

## [3.1.0] - 2026-02-13

### 🚀 Features

- *(cli)* Add SKIM_OPTIONS_FILE (#972)
- Add set-preview-cmd action to change preview (#969)

## [3.0.1] - 2026-02-12

### 🐛 Bug Fixes

- Restart_matcher race condition (closes #970)

### 📚 Documentation

- Add link to sqlite_skim (#971) [skip ci]

### New Contributors
* @tzachar made their first contribution in [#971](https://github.com/skim-rs/skim/pull/971)

## [3.0.0] - 2026-02-12

### Changes

#### For everyone

Memory usage was optimized, bringing a ~25% reduction in memory usage in our benches. Thanks to @kimono-koans for the initial idea and help with this.

#### For CLI users

- Added a `:pty` preview-window flag that will make the preview run in a PTY. This allows for more interactive commands and more complicated display, including running `sk` itself inside `sk`'s preview (run `SKIM_DEFAULT_OPTIONS='--preview "sk" --preview-window ":pty"' sk` for the extreme version).
    Note: the `pty` preview does not take input (for now). For instance, scrolling in paged output will not work.
- Readded `--sync` functionality after it was broken in v1

#### For library users

- A more fine-grained control over skim's event loop is now possible using `tokio` and the new methods on `Skim`. Check them out if you want to interact with the skim instance while it is running.
- [**breaking**] The `SkimOptionsBuilder`'s setter methods are back to taking raw `&str`s instead of `String`s. This should match the behavior pre-v1, sorry for the extra work that some of you already put in to migrate.

### 🚀 Features

- Interactive pty preview & concurrency optimizations (#952)
- Optimize match_item to use ref and not Arc (#962)
- Reduce DefaultSkimItem memory footprint by around 25% by default (#966)
- [**breaking**] Use smarter setters, remove the need for Some(...) and String::from() in setters
- Readd `--sync` functionality
- *(lib)* Add fine-grained control over skim's event loop (#968)

### 🐛 Bug Fixes

- Manually patch modifiers (closes #945)
- Implement cursor_pos_from_tty ourselves (#963)
- Run preview on move after selection

### 📚 Documentation

- Specify nightly version in README
- Update nightly version [skip ci]
- Detail `pty` preview window flag [skip ci]

### ⚙️ Miscellaneous Tasks

- Ignore coverage files [skip ci]
- Add coverage flag to README
- Test matchers
- Update frizbee and nightly version
- *(ci)* Make codecov less aggressive

### New Contributors
* @kimono-koans made their first contribution in [#962](https://github.com/skim-rs/skim/pull/962)

## [2.0.2] - 2026-02-02

### 🐛 Bug Fixes

- Fix preview_fn

### ⚙️ Miscellaneous Tasks

- Update interactive mode examples (closes #943)

## [2.0.1] - 2026-02-01

### 🐛 Bug Fixes

- *(linux)* Run preview in a PTY (closes #894) (#897)

## [2.0.0] - 2026-01-31

### 🚀 Features

- [**breaking**] **library** Send & receive items in batches (#938)
	This should not affect TUI users other than in improving the app's performance

### ⚙️ Miscellaneous Tasks

- Add valgrind and thread sanitizer test profiles [skip ci]

## [1.11.2] - 2026-01-29

### 🐛 Bug Fixes

- Always make ctrl-d abort (closes #941)

## [1.11.1] - 2026-01-29

### 🐛 Bug Fixes

- Do not enter TUI early if the matcher needs restarting before ingestion done (closes #940)

### ⚙️ Miscellaneous Tasks

- Add nix flake for dev [skip ci]
- Reduce FPS for better performance

## [1.11.0] - 2026-01-27

### 🚀 Features

- Add custom action for lib usage (closes #537)

## [1.10.0] - 2026-01-27

### 🚀 Features

- Add `--normalize` to ignore accents etc. when matching (closes #453) (#914)

### 🐛 Bug Fixes

- *(frizbee)* Correctly compute max_typos
- Make `-1` reset highlights (#937)
- Always display item_list (closes #939)

## [1.9.1] - 2026-01-27

### 🐛 Bug Fixes

- Clear screen when not in fullscreenon bash & fish (#936)

### New Contributors
* @phanen made their first contribution in [#936](https://github.com/skim-rs/skim/pull/936)

## [1.9.0] - 2026-01-26

### 🚀 Features

- *(frizbee)* Adaptive max_typos value
- *(theme)* Add catppuccin themes

## [1.8.1] - 2026-01-26

### 🐛 Bug Fixes

- Correctly flush buffered stderr

## [1.8.0] - 2026-01-26

### 🚀 Features

- Parse ansi codes in prompt

### 🐛 Bug Fixes

- Header and header-lines order in reverse layout
- Correctly overlay header styles
- Make select-1 and exit-0 work again (closes #916) (#933)
- Fix cursor blinking (closes #932) (credits to @lilydjwg)

### 🧪 Testing

- Review snapshots

### ⚙️ Miscellaneous Tasks

- Add matrix room to readme

## [1.7.2] - 2026-01-25

### 🐛 Bug Fixes

- Correct cursor position when using reverse and border (closes #928)

## [1.7.1] - 2026-01-25

### 🐛 Bug Fixes

- Y cursor pos in reverse mode (closes #931)

## [1.7.0] - 2026-01-25

### 🚀 Features

- Add borders to all widgets (#930)

### 🐛 Bug Fixes

- Correctly merge base styles
- Correctly display all header lines
- Correctly toggle prompt on ToggleInteractive (closes #925)
- Fix printf sometimes replacing recursively
- Interrupt the reader thread when stopping
- Replace {n} with an empty string when no item is selected
- Revert case-insensitive action_chain
- Re-enable query/cmd-query distinction and switching
- Correctly compute character width for cursor display (closes #929)

### ⚙️ Miscellaneous Tasks

- Cleanup changelog [skip ci]

## [1.6.0] - 2026-01-23

### 🚀 Features

- Add `--remote` flag to call remote (`--listen`) instances (#915)

### 🐛 Bug Fixes

- Make no-sort work again

### 🧪 Testing

- Remove insta_ prefixes after finalizing tests migration

## [1.5.4] - 2026-01-23

### 🐛 Bug Fixes

- Do not override {} with {q} in interactive mode
- Remove unnecessary clone in printf
- Correctly merge styles & do not reset them by default (#918)
- Translate frizbee's byte indices into char indices

### 📚 Documentation

- Customize man page

## [1.5.3] - 2026-01-22

### 🐛 Bug Fixes

- Quote expanded items independently (#910)
- Escape last `;` in env var value before passing to tmux (#912)

### New Contributors
* @mathieu-lemay made their first contribution in [#912](https://github.com/skim-rs/skim/pull/912)

## [1.5.2] - 2026-01-22

### 🐛 Bug Fixes

- Ignore `{+}` expressions when splitting action chains (closes #910)
- Strip ansi from expanded items (#910)

## [1.5.1] - 2026-01-22

### 🐛 Bug Fixes

- Correctly expand `{+}` to current when no items are selected (cl… (#913)

## [1.5.0] - 2026-01-22

### 🚀 Features

- Add `set-query` action to update the input (closes #657) (#907)

### 🐛 Bug Fixes

- Make case option work with non-ascii input (closes #454)

### ⚙️ Miscellaneous Tasks

- Fix tests link in PR template [skip ci]

## [1.4.0] - 2026-01-21

### 🚀 Features

- Split-match (#906)

### 📚 Documentation

- Reflect need for nightly rust in install section [skip ci]

## [1.3.2] - 2026-01-21

### 🐛 Bug Fixes

- Better spinner debounce behavior to avoid flickering (closes #904)

### 📚 Documentation

- Update README install section
- Add details to interactive mode in manpage (closes #805) (#816)

### 🧪 Testing

- Use insta for applicable integration tests, making them cross-p… (#903)

## [1.3.1] - 2026-01-21

### 🐛 Bug Fixes

- Allow layout to override reverse (closes #901)

### 🧪 Testing

- Allow multiple bench runs for better consistency
- More reproducible and more precise bench [skip ci]

### ⚙️ Miscellaneous Tasks

- Optimized release builds

## [1.3.0] - 2026-01-20

### 🚀 Features

- Typo resistant matcher using frizbee from blink.cmp (#891)

## [1.2.0] - 2026-01-20

### 🚀 Features

- Add no-strip-ansi flag (#898)

### 🐛 Bug Fixes

- Run preview in a PTY (closes #894)

## [1.1.2] - 2026-01-20

### 🐛 Bug Fixes

- Half page down scrolls down
- Use ansi-stripped raw item in preview expansion

## [1.1.1] - 2026-01-19

### 🐛 Bug Fixes

- Use item text in printf
- Parse ansi codes in header
- Use item output for fields

### 🧪 Testing

- Fix preview_nul

### ⚙️ Miscellaneous Tasks

- Update crossterm version requirement to pass crates.io publish checks

## [1.1.0] - 2026-01-19

### 🚀 Features

- Wrap items

### 🐛 Bug Fixes

- Delete outside char boundaries
- Preview on large binaries does not hang or mangle the tui

### 🧪 Testing

- Fix wrap test (#896)

## [1.0.1] - 2026-01-19

### 🐛 Bug Fixes

- Disable compact_matcher feature

## [1.0.0-pre11] - 2026-01-17

### 🐛 Bug Fixes

- Always use cursor/selector colors (#892)

### 🧪 Testing

- Fix flaky tests

### ⚙️ Miscellaneous Tasks

- *(changelog)* Ignore release commits

## [1.0.0-pre10] - 2026-01-17

### 🐛 Bug Fixes

- Only expand selection in {+} for commands

### ⚙️ Miscellaneous Tasks

- Add pointer/marker as aliases for selector/multi-selector

## [1.0.0-pre9] - 2026-01-16

### 🐛 Bug Fixes

- Matcher race condition at startup

## [1.0.0-pre8] - 2026-01-16

### 🚀 Features

- Add print-header flag (and readd print-score) (closes #470)

### 🐛 Bug Fixes

- *(ui)* Use current highlight for the current item (closes #889) (#890)

### 🧪 Testing

- Remove useless listen tests

## [1.0.0-pre7] - 2026-01-16

### 🚀 Features

- Add `listen` flag (closes #719)

### 🐛 Bug Fixes

- Fix listen flag on macos (#888)
- Correctly parse wrap arg in preview options

### 🧪 Testing

- Add tests for listen flag

## [1.0.0-pre6] - 2026-01-15

### 🚀 Features

- Add cycle flag (closes #553)
- Add disabled flag (closes #500)
- Add nushell completion support (closes #459)
- Add --shell-bindings flag to get bindings at runtime

### 🐛 Bug Fixes

- Disable completions without cli feature
- Fix build without default features

### ⚙️ Miscellaneous Tasks

- Add exhaustive_match macro for enum building from str

## [1.0.0-pre5] - 2026-01-15

### 🚀 Features

- *(ui)* Add selector and multi-selector options to set the itemlist icons
- *(ui)* Allow setting modifiers (closes #871)

## [1.0.0-pre4] - 2026-01-14

### 🚀 Features

- 120 FPS

### 🐛 Bug Fixes

- *(cmd)* [**breaking**] Always use `sh` for all command executions

### ⚙️ Miscellaneous Tasks

- Regenerate CHANGELOG.md

## [1.0.0-pre3] - 2026-01-14

### 🐛 Bug Fixes

- Fix terminal height management

### ⚙️ Miscellaneous Tasks

- Release v1.0.0-pre3

## [1.0.0-pre2] - 2026-01-14

### 🚀 Features

- *(ci)* Add crates.io publish to release CI

### 🐛 Bug Fixes

- Manually acquire cursor pos (closes #885) (#886)

### ⚙️ Miscellaneous Tasks

- Remove unneeded deps (#884)
- Release

## [1.0.0-pre1] - 2026-01-13

### 🚀 Features

- *(ui)* [**breaking**] Ratatui migration (#864)

### ⚙️ Miscellaneous Tasks

- Remove workspace (#883)

### New Contributors
* @rusty-snake made their first contribution in [#872](https://github.com/skim-rs/skim/pull/872)
* @peccu made their first contribution in [#845](https://github.com/skim-rs/skim/pull/845)
* @azarmadr made their first contribution in [#841](https://github.com/skim-rs/skim/pull/841)

## [0.20.5] - 2025-08-09

### 🐛 Bug Fixes

- Compile without the cli feature (#834)

### ⚙️ Miscellaneous Tasks

- *(release)* Release (#835)

## [0.20.4] - 2025-08-02

### 🚀 Features

- *(e2e)* Add Dockerfile to run E2E

### 🐛 Bug Fixes

- *(options)* Allow border to be used without args
- *(ci)* Fetch whole history to avoid PR recreation

### ⚙️ Miscellaneous Tasks

- *(ci)* Revert to a more vanilla release-plz config
- Remove unreleased section from changelog
- *(release)* Release (#831)

## [0.20.3] - 2025-07-27

### ⚙️ Miscellaneous Tasks

- *(release)* Release (#826)

## [0.20.2] - 2025-06-29

### 📚 Documentation

- *(e2e)* Add contributing section (#817)

### ⚙️ Miscellaneous Tasks

- *(release)* Release (#818)

### New Contributors
* @azat made their first contribution in [#783](https://github.com/skim-rs/skim/pull/783)

## [0.20.1] - 2025-06-21

### 🐛 Bug Fixes

- Min-query-length in interactive mode (#814)

### ⚙️ Miscellaneous Tasks

- *(release)* Release (#815)

## [0.20.0] - 2025-06-21

### 🚀 Features

- *(ui)* Respect NO_COLOR environment variable (#804)

### ⚙️ Miscellaneous Tasks

- *(release)* Release (#813)

### New Contributors
* @saidelmark made their first contribution in [#804](https://github.com/skim-rs/skim/pull/804)

## [0.19.0] - 2025-06-21

### 🚀 Features

- Add min query length option (#806)

### ⚙️ Miscellaneous Tasks

- *(release)* Release (#811)

## [0.18.0] - 2025-05-30

### 🚀 Features

- *(shell)* Improve shell completion with dynamic generation (#790)

### 🐛 Bug Fixes

- *(ci)* Remove version from pr name

### 📚 Documentation

- *(contributing)* Refine guidelines for GPT-assisted development
- Improve theming documentation (#788)
- Improve wording in README and options.rs (#789)

### ⚙️ Miscellaneous Tasks

- Generate changelog
- *(release)* Release (#792)

## [0.17.3] - 2025-05-20

### 🐛 Bug Fixes

- *(shell)* Fix zsh tmux args in key bindings (#777)
- *(shell)* Remove duplocate tmux height arg fixes #776 (#778)

### 💼 Other

- Set keybinding right before printing special character (#774)

### ⚙️ Miscellaneous Tasks

- Generate changelog using git cliff
- *(release)* Release v0.17.3 (#782)

### New Contributors
* @ajeetdsouza made their first contribution in [#774](https://github.com/skim-rs/skim/pull/774)

## [0.17.2] - 2025-05-04

### 🐛 Bug Fixes

- *(tmux)* Force sh as shell for tmux mode (#765)
- *(ci)* Remove release commits filter

### ⚙️ Miscellaneous Tasks

- *(ci)* Remove temp workflow
- *(release)* Release v0.17.2 (#766)

## [0.17.1] - 2025-05-04

### 🚀 Features

- *(ci)* Manually update versions

### 🐛 Bug Fixes

- *(cargo)* Fix tuikit re-export
- *(ci)* More generic pr name
- *(ci)* Split release pr and gh release
- *(cargo)* Fix tuikit readme path
- *(ci)* Fix broken ci after migration

### 🧪 Testing

- *(ci)* Show context
- *(ci)* Test trigger (#761)

### ⚙️ Miscellaneous Tasks

- *(ci)* Only release after merge
- Release (#760)
- *(cargo)* Update to 2024 edition (#764)
- *(ci)* Update dependencies

## [0.17.0] - 2025-05-04

### 🐛 Bug Fixes

- Fix local dependencies

## [common-v0.1.0] - 2025-05-04

### 🚀 Features

- *(tui)* Add tuikit as workspace member and update (#741)
- *(shell)* Readd completions (#726) (#739)

### 🐛 Bug Fixes

- *(cargo)* Fix workspace packages
- *(ci)* Remove leftover package
- *(ci)* Add metadata to common package

### ⚙️ Miscellaneous Tasks

- *(tuikit)* Bring skim-rs/tuikit#43 (#743)
- *(ci)* Back to manifest release
- *(ci)* Readd manifest manually
- *(ci)* Revert action
- *(ci)* Use linked changelog
- *(ci)* Disable skim prefix in tag
- *(ci)* Test without extra packages
- *(ci)* Readd all components
- *(ci)* Release every package at the same version
- *(ci)* Release whole workspace at once
- *(ci)* Update manifest
- *(ci)* Readd all packages as well as root
- *(ci)* Better handling of packages in release
- *(ci)* Unlink versions
- *(ci)* Set package names
- *(ci)* Explicitely set root component
- *(ci)* Explicitely set last release sha
- *(ci)* Use previous versions for packages
- *(ci)* Migrate to release-plz
- *(ci)* Update release-plz changelog format
- *(ci)* Update release-plz changelog format
- *(ci)* Split release actions
- Release (#756)
- *(ci)* Do not publish extra packages
- *(ci)* Release on all commits
- *(ci)* Make local packages publishable

## [0.16.2] - 2025-04-26

### 🚀 Features

- *(zsh)* [**breaking**] Sort history items by timestamp

### 🐛 Bug Fixes

- *(tmux)* Check if TMUX is set (closes #734) (#736)
- *(filter)* Fix broken pipe while writing results to locked stdout (closes #733) (#737)

### 📚 Documentation

- *(tmux)* Add note about env var (#732)
- *(tmux)* Fix docs formatting

### 🧪 Testing

- *(ci)* Try a simpler release-please config

### ⚙️ Miscellaneous Tasks

- Move changelog to subdir (#740)
- *(master)* Release 0.16.2 (#738)

## [0.16.1] - 2025-03-06

### 🐛 Bug Fixes

- Hasten deprecation of expect after #703

### ⚙️ Miscellaneous Tasks

- Manually update release-please manifest after release
- *(master)* Release 0.16.1 (#712)

## [0.16.0] - 2025-01-23

### 🚀 Features

- Add preview callback (#407)

### 🐛 Bug Fixes

- *(docs)* Fix README lib example
- *(term)* Clamp height option (#690)

### 📚 Documentation

- *(readme)* Correct fzf library statement in README (#679)

### 🧪 Testing

- *(ci)* Test previous fixes
- *(ci)* Test previous fixes
- *(ci)* Try removing the packages altogether

### ⚙️ Miscellaneous Tasks

- Remove lazy_static (#687)
- Fix clippy warning in rust 1.84 (#688)
- *(ci)* Try to fix release-please on extra packages
- *(ci)* Do not search commits on e2e & xtask
- *(ci)* Try releasing as 0.1.0
- Release master (#672)
- Release master (#691)

### New Contributors
* @alexxbb made their first contribution in [#407](https://github.com/skim-rs/skim/pull/407)
* @alexandregv made their first contribution in [#679](https://github.com/skim-rs/skim/pull/679)

## [0.15.7] - 2024-12-27

### 🐛 Bug Fixes

- Remove atty (#671)

### ⚙️ Miscellaneous Tasks

- Release master (#670)

### New Contributors
* @gallois made their first contribution in [#671](https://github.com/skim-rs/skim/pull/671)

## [0.15.6] - 2024-12-26

### 🐛 Bug Fixes

- Fix non-functional vim plugin (#659)
- Update rank to follow the readded index tiebreak (#669)

### ⚙️ Miscellaneous Tasks

- Release master (#656)

### New Contributors
* @egrieco made their first contribution
* @dotdash made their first contribution in [#659](https://github.com/skim-rs/skim/pull/659)

## [0.15.5] - 2024-12-04

### 🐛 Bug Fixes

- Revert README overwrite
- Fix --tmux quoting (#643)

### 📚 Documentation

- Missing backtick in install commands (#646)
- Add note about fuzziness of interactive examples (fixes #543)

### ⚙️ Miscellaneous Tasks

- Release master (#647)
- Fix release-please config
- Fix release config
- Release master (#655)

### New Contributors
* @genskyff made their first contribution in [#646](https://github.com/skim-rs/skim/pull/646)

## [0.15.4] - 2024-12-01

### 🐛 Bug Fixes

- Fix token permissions for release file
- Clippy pedantic on lib.rs

### ⚙️ Miscellaneous Tasks

- Cargo fmt
- Release master (#642)

## [0.15.3] - 2024-12-01

### 🐛 Bug Fixes

- Fix missing var in CI
- Clippy pedantic on main.rs

### ⚙️ Miscellaneous Tasks

- Remove cli feature from skim
- Cargo fmt
- Release master (#641)

## [0.15.2] - 2024-12-01

### 🐛 Bug Fixes

- Do not run tests in release workflow
- Make item module public (closes #568)

### ⚙️ Miscellaneous Tasks

- Release master (#640)

### New Contributors
* @skim-rs-bot[bot] made their first contribution in [#640](https://github.com/skim-rs/skim/pull/640)

## [0.15.1] - 2024-12-01

### 🐛 Bug Fixes

- Fix ci
- Fix urls in cargo.toml

### ⚙️ Miscellaneous Tasks

- Generate files in PR (#638)
- Fix push
- Test push with explicit ref
- Use cache for xtask
- Simplify release ci
- Use PAT for release-please to trigger downstream ci
- Use gh app for token
- Use gh app for push
- Manually use gh app for push
- Skip ci on modified files
- Use token in checkout
- Exit success when nothing to commit
- Avoid duplicate test runs
- Cleanup
- Release master (#639)

## [0.15.0] - 2024-12-01

### 🚀 Features

- *(tui)* Add info hidden (#630)

### 🐛 Bug Fixes

- *(ci)* Fix clippy os
- *(ci)* Set release-please path
- Undo sk-tmux deprecation
- *(ci)* Release-please permissions on job level
- *(ci)* Use subpath for release-please outputs
- *(ci)* Remove needs in release-please condition
- *(ci)* Use different syntax for conditions
- *(ci)* Add intermediary step for release
- *(ci)* Use release-please in workspace root
- *(ci)* Test with different release-please config
- *(ci)* Set skim version
- *(ci)* Set skim changelog path
- *(ci)* Use absolute path for changelog
- *(ci)* Do not bump major
- *(ci)* Bump minor for feat
- *(ci)* Use correct tag
- *(ci)* Remove string from cond
- *(ci)* Fix templating
- *(ci)* Fix extra dot
- *(ci)* Use stable toolchain
- *(ci)* Remove extra modules
- *(ci)* Skip extra packages
- *(ci)* Replace underscore with dashes
- Set toolchain

### 🧪 Testing

- Migrate e2e to rust (#629)
- *(ci)* Try downgrading cargo.toml
- *(ci)* Test with crate root
- *(ci)* Test with subpath
- *(ci)* Add debug
- *(ci)* Fix dash in test
- *(ci)* Check for string

### ⚙️ Miscellaneous Tasks

- Readd crate to release-please
- Fix release-please target branch
- Fix condition
- Release master (#632)
- Release master (#633)
- Cleanup failed releases
- Release master (#634)
- Release master (#635)
- Release master (#636)
- Release master (#637)

### New Contributors
* @github-actions[bot] made their first contribution in [#637](https://github.com/skim-rs/skim/pull/637)

## [0.14.3] - 2024-11-28

### 🚀 Features

- Readd index tiebreak (#609)
- [**breaking**] Do not check for expect before printing the argument of accept… (#625)
- Add `--tmux` flag (deprecates sk-tmux, fixes #596) (#603)

### 🐛 Bug Fixes

- Allow combined multiple args (fixes #622) (#623)

### 📚 Documentation

- Update changelog from github releases (#620)
- Link all PRs, issues, commits and authors in CHANGELOG (#621)
- Add fzf-lua and nu_plugin_skim to the README (#626)

### ⚙️ Miscellaneous Tasks

- Bump unicode-width from 0.1.14 to 0.2.0 (#616)
- Bump nix from 0.25.1 to 0.29.0 (#614)
- Bump env_logger from 0.9.3 to 0.11.5 (#615)
- Improve PR ci (#617)
- Remove ci dir (#627)

### New Contributors
* @khafatech made their first contribution in [#605](https://github.com/skim-rs/skim/pull/605)
* @praveenperera made their first contribution in [#621](https://github.com/skim-rs/skim/pull/621)

## [0.13.0] - 2024-11-25

### 🚀 Features

- Allow more flexibility for use as a library (#613)

### ⚙️ Miscellaneous Tasks

- Add pull request template (#608)

## [0.12.0] - 2024-11-24

### 🚀 Features

- Add reload action (#604)

## [0.11.12] - 2024-11-24

### 🐛 Bug Fixes

- Remove index tiebreak from shell bindings (#611)

### ⚙️ Miscellaneous Tasks

- Remove some platform-specific quirkinesses from e2e (#602)

### New Contributors
* @crodjer made their first contribution in [#413](https://github.com/skim-rs/skim/pull/413)

## [0.11.11] - 2024-11-22

### 💼 Other

- Readd version arg (#606)

## [0.11.1] - 2024-11-21

### 🐛 Bug Fixes

- Fix github publish action

## [0.11.0] - 2024-11-20

### 🚀 Features

- Use clap & derive for options, manpage & completions (#586)

### 💼 Other

- "Package Managers": add Portage
- Remove unuseful entries (#382)

### 📚 Documentation

- *(discord)* Discord invitation link

### ⚙️ Miscellaneous Tasks

- Fix clippy
- Remove atty (#587)
- Remove bitflags (#579)

### New Contributors
* @LoricAndre made their first contribution in [#586](https://github.com/skim-rs/skim/pull/586)
* @otto-dev made their first contribution in [#468](https://github.com/skim-rs/skim/pull/468)
* @jgarte made their first contribution in [#487](https://github.com/skim-rs/skim/pull/487)
* @iamb4uc made their first contribution in [#560](https://github.com/skim-rs/skim/pull/560)
* @hellux made their first contribution in [#563](https://github.com/skim-rs/skim/pull/563)
* @reneegyllensvaan made their first contribution in [#461](https://github.com/skim-rs/skim/pull/461)
* @jirutka made their first contribution in [#449](https://github.com/skim-rs/skim/pull/449)
* @rspencer01 made their first contribution in [#433](https://github.com/skim-rs/skim/pull/433)
* @marcoieni made their first contribution in [#382](https://github.com/skim-rs/skim/pull/382)
* @ymnejmi made their first contribution in [#551](https://github.com/skim-rs/skim/pull/551)
* @sisrfeng made their first contribution
* @vitaly-zdanevich made their first contribution

## [0.10.2] - 2022-11-08

### 🐛 Bug Fixes

- Print version from Cargo.toml with latest clap

### New Contributors
* @anthraxx made their first contribution

## [0.10.0] - 2022-10-28

### ⚙️ Miscellaneous Tasks

- Update deps and fix lots of clippy lints

### New Contributors
* @yazgoo made their first contribution in [#472](https://github.com/skim-rs/skim/pull/472)
* @EdenEast made their first contribution
* @grant0417 made their first contribution
* @mgttlinger made their first contribution
* @TD-Sky made their first contribution
* @dependabot[bot] made their first contribution
* @io12 made their first contribution
* @terror made their first contribution
* @PCouaillier made their first contribution
* @sweenu made their first contribution

## [0.9.4] - 2021-02-15

### 💼 Other

- Update

### ⚙️ Miscellaneous Tasks

- *(cargo)* Fix documentation link

### New Contributors
* @x4121 made their first contribution
* @Mephistophiles made their first contribution
* @n8henrie made their first contribution
* @marcusbuffett made their first contribution
* @mb720 made their first contribution
* @pickfire made their first contribution
* @sirwindfield made their first contribution

## [0.9.3] - 2020-11-02

### 🐛 Bug Fixes

- Ansi parse error for multi-bytes string

## [0.9.1] - 2020-10-20

### 🚀 Features

- Support initial scroll for preview window

### 🐛 Bug Fixes

- Ansi merge fragments (typo)
- Tiebreak should contains score by default
- Reduce flickering of preview window
- Multiple preview options won't merge
- Clippy
- Pre-select-items select '' by default
- Preview's scroll could be 0

## [0.9.0] - 2020-10-18

### 🚀 Features

- Unicode spinner
- Implement `--keep-right`
- Support skip-to-pattern

### 🐛 Bug Fixes

- Orderedvec won't preserve insertion order
- Upgrade fuzzy-matcher to fix wrong matching indices
- Ensure the matching range is within bound
- Some options are broken (introduced by 08bc067)
- Do no auto scroll for customized items
- Multiple selection (regression in 1d72fca)

### 💼 Other

- Ansi color were not shown for DefaultSkimItem

### 🚜 Refactor

- Demangle lib and bin implementations
- Separate MatchResult from MatchedItem

### New Contributors
* @pkubik made their first contribution
* @wucke13 made their first contribution

## [0.8.2] - 2020-06-26

### 🐛 Bug Fixes

- Preview's fields should based on orig text

### 💼 Other

- Move filter function to binary
- Exit gracefully on SIGPIPE error(see PR#279)
- Handle print0 parameters correctly in filter mode

### 🚜 Refactor

- DefaultSkimItem now accept string

### New Contributors
* @marsam made their first contribution
* @caixiangyue made their first contribution
* @emmanueltouzery made their first contribution
* @BlindingDark made their first contribution
* @aldhsu made their first contribution

## [0.8.0] - 2020-02-23

### 🚀 Features

- Support left click event on selection list

### 🐛 Bug Fixes

- Ensure screen is rendered with item

### 💼 Other

- "enter" key not printed with expect keys
- Support case insensitive in exact mode
- Case insensitive + refactor engine

## [0.7.0] - 2020-01-15

### 💼 Other

- *(src/ansi.rs)* Use pattern match to destruct Option wrapper.

### 📚 Documentation

- Add installation instructions for arch linux

### ⚙️ Miscellaneous Tasks

- Update derive_builder to 0.9

### New Contributors
* @ammgws made their first contribution
* @alexreg made their first contribution
* @cireu made their first contribution

## [0.6.7] - 2019-05-31

### 💼 Other

- Use as a library: remove extraneous line in example code.
- Remove extraneous line.
- Remove extraneous line.
- Add crates.io svg.

### New Contributors
* @chmp made their first contribution
* @ngirard made their first contribution

## [0.6.5] - 2019-04-01

### 🐛 Bug Fixes

- Wrong matches on empty lines

## [0.6.3] - 2019-03-25

### 🐛 Bug Fixes

- Number of matched items not show correctly
- Matcher is slow to kill

## [0.6.2] - 2019-03-19

### 🚀 Features

- Header-lines

### 🐛 Bug Fixes

- Compilation error of examples

## [0.6.0] - 2019-03-17

### 💼 Other

- Rotate mode

## [0.5.3] - 2019-02-20

### 💼 Other

- Create new variable for lines used by skim
- Update usage string.
- Return slice instead of new vector
- Draw status after query
- Return early if possible

### New Contributors
* @dfreese made their first contribution
* @lilydjwg made their first contribution
* @RemiliaForever made their first contribution
* @bennyyip made their first contribution
* @Konfekt made their first contribution
* @Lompik made their first contribution
* @light4 made their first contribution

## [0.3.0] - 2017-09-21

### 🐛 Bug Fixes

- Main window did not earse correctly
- Some lines now shown if too long
- Skim cannot show empty lines
- Alternate screen is not switched off on exit
- Ansi color not shown correctly in main area
- Toggle will panic if there is no item matched

### New Contributors
* @tiziano88 made their first contribution
* @supermarin made their first contribution

## [0.2.1-beta.2] - 2017-01-19

### 🚜 Refactor

- Use filter_map instead of map then filter

### New Contributors
* @anchepiece made their first contribution
* @brookst made their first contribution
* @SirVer made their first contribution
* @akiradeveloper made their first contribution

## [0.2.0] - 2017-01-03

### 🐛 Bug Fixes

- Model will not redraw from the 1 line
- Reader: reader and sender will lock each other.

### New Contributors
* @leoyvens made their first contribution
* @mohamedhayibor made their first contribution

## [0.1.1-rc2] - 2016-07-19

### 🐛 Bug Fixes

- #4 exit with non-zero status on cancel.
- Fields result in incorrect output with ANSI enabled.

### 💼 Other

- Remove debug code

## [0.1-alpha] - 2016-07-01

### New Contributors
* @lotabout made their first contribution
* @ made their first contribution

<!-- generated by git-cliff -->
