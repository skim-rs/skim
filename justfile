alias pr := pr-review

bump-version version:
    sed -i 's/^version = ".*"/version = "{{ version }}"/' ./Cargo.toml

generate-files:
    SKIM_DEFAULT_OPTIONS= cargo run -- --man > ./man/man1/sk.1
    SKIM_DEFAULT_OPTIONS= cargo run -- --shell bash > ./shell/completion.bash
    SKIM_DEFAULT_OPTIONS= cargo run -- --shell zsh > ./shell/completion.zsh
    SKIM_DEFAULT_OPTIONS= cargo run -- --shell fish > ./shell/completion.fish
    SKIM_DEFAULT_OPTIONS= cargo run -- --shell nushell > ./shell/completion.nu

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

bench-plot bins="./target/release/sk sk fzf":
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

    cargo bench --bench cli -- plot -i /tmp/bench.json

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
