setopt errexit
fail() { print -ru2 -- "$*"; exit 1; }
autoload -Uz compinit
compinit -D
source ./bindings.zsh
[[ $(bindkey '^T') == *skim-file-widget && $(bindkey '^R') == *skim-history-widget ]] || fail 'ZLE widgets not installed'
[[ $(bindkey '^I') == *skim-completion ]] || fail 'Tab binding not installed'

sk() {
  print -rl -- "$@" > picker-args
  cat > picker-input
  print -r -- "$PICK"
}
export TMUX_PANE=%1 SKIM_TMUX_OPTS='center, 75%,40%'
export SKIM_CTRL_T_COMMAND="printf '%s\\n' ' two \\words '"
PICK=' two \words '
selected=$(__fsel)
[[ $selected == "${(q)PICK} " ]] || fail "incorrect widget insertion: $selected"
[[ $(<picker-input) == "$PICK" ]] || fail 'wrong file widget input'
grep -Fxq -- '--tmux=center, 75%,40%' picker-args
grep -Fxq -- '--popup-name=skim: files' picker-args

# Invoke path completion without a line editor; only the redraw needs ZLE.
zle() { [[ $1 == reset-prompt ]]; }
_skim_compgen_path() { print -r -- "$PICK"; }
unset SKIM_TMUX_OPTS TMUX_PANE
_skim_path_completion 'two' 'vim '
[[ $LBUFFER == "vim ${(q)PICK} " ]] || fail "incorrect path completion: $LBUFFER"
grep -Fxq -- 'two' picker-args

# _arguments is ZLE's candidate sink; capture the generated argument specs.
_arguments() { print -rl -- "$@" > candidates; }
for script in completion.zsh generated.zsh; do
  unfunction _sk
  compdef -d sk
  source "./$script"
  [[ ${_comps[sk]} == _sk ]] || fail "$script did not register sk"
  _sk
  grep -Fq -- '--print-query[' candidates || fail "$script did not offer --print-query"
done
