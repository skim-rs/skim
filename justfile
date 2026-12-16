alias pr := pr-review

bump-version version:
    sed -i 's/^version = ".*"/version = "{{ version }}"/' ./Cargo.toml

# Generate the man page and shell completions into `out`
generate-files out=".":
    mkdir -p "{{ out }}/man/man1" "{{ out }}/shell"
    SKIM_DEFAULT_OPTIONS= cargo run -- --man > "{{ out }}/man/man1/sk.1"
    SKIM_DEFAULT_OPTIONS= cargo run -- --shell bash > "{{ out }}/shell/completion.bash"
    SKIM_DEFAULT_OPTIONS= cargo run -- --shell zsh > "{{ out }}/shell/completion.zsh"
    SKIM_DEFAULT_OPTIONS= cargo run -- --shell fish > "{{ out }}/shell/completion.fish"
    SKIM_DEFAULT_OPTIONS= cargo run -- --shell nushell > "{{ out }}/shell/completion.nu"

# Fail if the generated files differ from what `generate-files` produces
check-generated-files:
    #!/usr/bin/env bash
    set -euo pipefail
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    {{ just_executable() }} generate-files "$tmp"
    status=0
    for f in $(cd "$tmp" && find . -type f); do
        diff -u "$f" "$tmp/$f" || status=1
    done
    exit "$status"

changelog version:
    git cliff -p CHANGELOG.md -t 'v{{ version }}' -u

release version: (bump-version version) generate-files (changelog version) test
    cargo generate-lockfile
    echo '{{ version }}' > shell/version.txt
    git add CHANGELOG.md Cargo.lock Cargo.toml man/ shell/
    git commit -m 'release: v{{ version }}'
    git tag 'v{{ version }}'
    read -p "Press any key to confirm pushing tag v{{ version }}"
    git push
    git push --tags

auto-release:
    just release $(git cliff --bumped-version | sed 's/v\(.*\)/\1/')

test target="":
    cargo test --doc
    cargo nextest run {{ target }}
    # Each e2e test creates and tears down its own Zellij session, so there is
    # no shared multiplexer session to clean up here.

bench-plot bins="HEAD sk fzf":
    #!/usr/bin/env bash

    set -euo pipefail

    declare -A inputs=(
      ["1"]=1
      ["10"]=10
      ["100"]=100
      ["1K"]=1000
      ["10K"]=10000
      ["100K"]=100000
      ["1M"]=1000000
      ["10M"]=10000000
      ["100M"]=100000000
    )

    echo "" > /tmp/bench.json
    for f in "${!inputs[@]}"; do
        p="benches/fixtures/$f.txt"
        n="${inputs[$f]}"
        if [ ! -f "$p" ]; then
          cargo bench --bench cli -- generate -n "$n" -f "$p"
        fi
        # The formula for `--stable-secs` might need adjusting if the number of results varies between runs with the same input
        cargo bench --bench cli -- run {{ bins }} -f "$p" --runs 10 --stable-secs "$(( 3 * $n / 10000000 )).5" --json  >> /tmp/bench.json
    done

    [ -f "benches/fixtures/chromium.txt" ] || {{ just_executable() }} bench-corpora
    for f in "chromium" "linux" "cjk"; do
      cargo bench --bench cli -- run {{ bins }} -f "benches/fixtures/$f.txt" --runs 10 --stable-secs 3 --json  >> /tmp/bench.json
    done

    cargo bench --bench cli -- plot -i /tmp/bench.json

# fzf does not publish its own corpora.
# Only git trees are fetched (no blobs), at pinned commits so runs stay comparable.
# - chromium.txt: Chromium src + public DEPS submodules (~1.43M lines), fzf's main corpus
#   (its 'linux' selectivity: 12.88% here vs 12.79% in fzf's notes)
# - linux.txt: Linux v7.3 source tree (~90K lines)
# - cjk.txt: Chinese repos whose paths are natively Chinese (~62K lines, ~97% non-ASCII)
# Rebuild real-world path corpora into benches/fixtures/
bench-corpora:
    #!/usr/bin/env bash
    set -euo pipefail
    out="$PWD/benches/fixtures"
    tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
    # list <url> <sha> [prefix] [subs]: print the files of one repo at <sha>, prefixed with [prefix];
    # with `subs`, also save its .gitmodules and submodule commits to $tmp
    list() {
        local d; d=$(mktemp -d -p "$tmp")
        git init -q --bare "$d"
        git -C "$d" fetch -q --filter=blob:none --depth 1 "$1" "$2" || { echo "skip $1" >&2; return 0; }
        git -C "$d" -c core.quotePath=false ls-tree -r "$2" | awk -F'\t' -v p="${3:-}" '$1 !~ / commit / {print p $2}'
        if [ "${4:-}" = subs ]; then
            git -C "$d" show "$2:.gitmodules" > "$tmp/gitmodules"
            git -C "$d" ls-tree -r "$2" | awk '$2=="commit" {print $3, $4}' > "$tmp/subs"
        fi
    }
    export -f list; export tmp GIT_TERMINAL_PROMPT=0 GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=credential.helper GIT_CONFIG_VALUE_0=

    list https://github.com/torvalds/linux c03c1a14507dfaf8b856c2608f9ac216021fc222 > "$out/linux.txt"

    while read -r sha repo; do
        list "https://github.com/$repo" "$sha" "${repo#*/}/"
    done > "$out/cjk.txt" <<'REPOS'
    ee2403d24dbe85fb33444133bb9ab98be5ea2f67 PKUanonym/REKCARC-TSC-UHT
    4a6d6f2088825f132521d848c2ea86cf9c9a7620 garychowcmu/daizhigev20
    7924c2821c364322a4d082f15871a9b61bf6bd42 LawRefBook/Laws
    6bc91edfdda6ee7a833bfeab27e3bca2adc8e4ce zhaoolee/ChineseBQB
    ed653c62efb2f8e2803ba30103b73131fd88628b QSCTech/zju-icicles
    e2b3f62213c77bb8c33c5be355f97625ea1b8b61 TapXWorld/ChinaTextbook
    b8594f81a89752241442f2ce267d6f66f96704ee chinese-poetry/chinese-poetry
    d091d4d43df88d6744e4c914825afa8f5019d95f USTC-Resource/USTC-Course
    44b2575bf42a02d0a38d9dada3f60335c95c5ec2 jackfrued/Python-100-Days
    fee5d2f7394c75bd5fb61b110c05a12a1b64c30c CyC2018/CS-Notes
    REPOS

    list https://chromium.googlesource.com/chromium/src d0e7a66f199080593db73009a00ea790b0affe3e "" subs > "$tmp/main.txt"
    # Private chrome-internal submodules fail and are skipped, as for any public checkout.
    xargs -P 16 -n 2 bash -c 'url=$(git config -f "$tmp/gitmodules" --get "submodule.$1.url") || exit 0; list "$url" "$0" "$1/" > "$tmp/sub-${1//\//_}.txt"' \
        < "$tmp/subs" 2> >(grep -v chrome-internal >&2 || true)
    cat "$tmp"/main.txt "$tmp"/sub-*.txt | LC_ALL=C sort > "$out/chromium.txt"

    wc -l "$out"/{chromium,linux,cjk}.txt

bench-filters fixture="1M":
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --release
    TARGET_DIR="$(cargo metadata --format-version 1 --no-deps | jq -r '.target_directory')"
    BIN_NAME="$(cargo metadata --format-version 1 --no-deps | jq -r '.packages[].targets[] | select( .kind | map(. == "bin") | any ) | .name')"
    BINARY_PATH="$TARGET_DIR/release/$BIN_NAME"
    env -u SKIM_DEFAULT_OPTIONS -u SKIM_OPTIONS_FILE -u FZF_DEFAULT_OPTS -u FZF_DEFAULT_OPTS_FILE hyperfine -S "cat ./benches/fixtures/{{ fixture }}.txt | $BINARY_PATH --filter test --typos" 'cat ./benches/fixtures/{{ fixture }}.txt | fzf --filter test'

pr-review id="":
    #!/usr/bin/env bash
    set -euo pipefail

    PR_ID="{{ id }}"
    if [[ -z "$PR_ID" ]]; then
      PR_ID="$(gh pr list | sk | cut -d'	' -f1)"
    fi
    echo "Checking out PR $PR_ID"

    gh pr checkout "$PR_ID"

    # Check the PR title
    PR_TITLE="$(gh pr view | head -n1 | sed 's@title:\s\+@@;s@skim-rs/skim#.*@@')"
    echo "Checking $PR_TITLE by simulating a git cliff generation"

    git cliff --from-context <(echo '[{"commits":[{"id": "foo", "message": "'$PR_TITLE'", "links": [], "author": {"name": "","timestamp":1}, "committer": {"name": "", "timestamp":0}, "merge_commit": false,"github":{"pr_labels":[], "is_first_time": false},"gitlab":{"pr_labels":[],"is_first_time":false},"gitea":{"pr_labels":[],"is_first_time":false},"bitbucket":{"pr_labels":[],"is_first_time":false},"azure_devops":{"pr_labels":[],"is_first_time":false}}],"submodule_commits":{},"github":{"contributors":[]},"gitlab":{"contributors":[]},"gitea":{"contributors":[]},"bitbucket":{"contributors":[]},"azure_devops":{"contributors":[]}}]') -s all | grep -Ev '^(## \[unreleased\]|)$' | grep -q '^.\+$'

    echo "Check done, PR title is valid"

    git diff master
    tty -s && read -p "Confirm code review ?"

    just generate-files
    (git add man/ shell/ && git commit -m 'chore: generate-files' && git push) || echo "Nothing to do"

coverage *args="":
    cargo +nightly llvm-cov nextest --ignore-run-fail --branch --lib --bins --examples --tests {{ args }}
    cargo +nightly llvm-cov report --html

clippy *args="":
    cargo clippy --all-targets {{ args }}

fmt *args="":
    cargo +nightly fmt {{ args }}

# SKIM_DEFAULT_OPTIONS is used by the recorded shell but never typed on screen.
# Watch it live from another terminal: tmux attach -r -t skim-demo
# Needs: tmux, asciinema, sk, rg, bat on $PATH.
# Record the README demo, upload it to asciinema.org and update the README link.
demo cols="120" rows="32":
    #!/usr/bin/env bash
    set -euo pipefail

    out="$(mktemp -d)/demo.cast"
    session=skim-demo
    tmux kill-session -t "$session" 2>/dev/null || true
    tmux new-session -d -s "$session" -x {{ cols }} -y {{ rows }} \
      -e "SKIM_DEFAULT_OPTIONS=${SKIM_DEFAULT_OPTIONS:-}" \
      asciinema rec --overwrite -c "env PS1='\$ ' bash --norc --noprofile" "$out"
    sleep 1.5 # let asciinema start

    # Type text at a human pace (~60 wpm, with jitter).
    type() {
      local s=$1 i
      for ((i = 0; i < ${#s}; i++)); do
        tmux send-keys -t "$session" -l "${s:i:1}"
        sleep "0.0$((RANDOM % 6 + 5))"
      done
    }
    # Key that moves to the next match: Up in the default bottom-up layout.
    # shortcut: only detects --layout reverse / --reverse in SKIM_DEFAULT_OPTIONS, set NEXT=Down by hand otherwise.
    NEXT=Up
    [[ ${SKIM_DEFAULT_OPTIONS:-} == *reverse* ]] && NEXT=Down
    key() { tmux send-keys -t "$session" "$@"; }
    run() { type "$1"; sleep 0.4; key Enter; }

    run "# skim: fuzzy-find files, with a live preview"
    sleep 1
    run "rg --files | sk --preview 'bat {} --color always'"
    sleep 2
    type "matcher"
    sleep 2
    for _ in 1 2 3; do key $NEXT; sleep 1.2; done
    key Enter
    sleep 2

    run "# Search every line, preview at the match. --split-match: 'path: content'"
    sleep 1
    run "rg -n . | sk --delimiter : --split-match --preview 'bat --color=always --highlight-line {2} {1}' --preview-window +{2}-/2"
    sleep 2
    type "match: impl fuzzymatcher"
    sleep 2
    for _ in 1 2 3; do key $NEXT; sleep 1.2; done
    key Enter
    sleep 2

    run "# Interactive mode: each query re-runs the command"
    sleep 1
    run "sk --ansi -i -c 'rg {q} --color=always'"
    sleep 2
    type "fn match"
    sleep 2
    for _ in 1 2; do key $NEXT; sleep 1.2; done
    key Enter
    sleep 3

    run "exit"
    while tmux has-session -t "$session" 2>/dev/null; do sleep 0.5; done

    echo "Recorded to $out (check it with: asciinema play $out)"
    read -rp "Press Enter to upload it and update the README, Ctrl-C to abort "
    url="$(asciinema upload "$out" | tee /dev/stderr | grep -Eo 'https://asciinema.org/a/[A-Za-z0-9]+' | head -n1)"
    [[ -n "$url" ]] || { echo "No asciinema URL in the upload output" >&2; exit 1; }
    # -i.bak and -E: portable between GNU and BSD (macOS) sed.
    sed -E -i.bak "s#https://asciinema.org/a/[A-Za-z0-9]+#$url#g" README.md && rm README.md.bak
    git diff --stat README.md
