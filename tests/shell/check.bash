set -e
set -o emacs
fail() { printf '%s\n' "$*" >&2; exit 1; }

# Preserve both the old function and its options, even after sourcing again.
original_vim() { COMPREPLY=('original result'); }
complete -o nospace -F original_vim vim
export SKIM_COMPLETION_DIR_COMMANDS=$'cd\ncustom-dir'
source ./bindings.bash
source ./bindings.bash
[[ $(complete -p vim) == *'-o nospace'*'-F _skim_path_completion vim' ]] || fail 'vim completion options lost'
[[ $(complete -p cat) == *'-F _skim_path_completion cat' ]] || fail 'path completion not installed'
[[ $(complete -p cd) == *'-F _skim_dir_completion cd' ]] || fail 'cd completion not installed'
[[ $(complete -p custom-dir) == *'-F _skim_dir_completion custom-dir' ]] || fail 'custom directory completion not installed'
if (( BASH_VERSINFO[0] > 4 || (BASH_VERSINFO[0] == 4 && BASH_VERSINFO[1] >= 4) )); then
    [[ $(bind -X) == *skim-file-widget* && $(bind -X) == *__skim_history__* ]] || fail 'Readline widgets not installed'
elif (( BASH_VERSINFO[0] < 4 )); then
    [[ $(bind -s) == *__skim_select__* && $(bind -s) == *__skim_history__* ]] || fail 'Readline macros not installed'
fi

COMP_WORDS=(vim ordinary)
COMP_CWORD=1
_skim_path_completion vim ordinary vim
[[ ${COMPREPLY[0]} == 'original result' ]] || fail 'normal completion did not delegate'

# Stub only the picker, not the widget or the completion function.
sk() {
    printf '%s\n' "$@" > picker-args
    cat > picker-input
    printf '%s\n' "$PICK"
}
export TMUX_PANE=%1 SKIM_TMUX_OPTS='center,75%,40%'
export SKIM_CTRL_T_COMMAND="printf '%s\\n' ' two words '"
PICK=' two words '
READLINE_LINE='echo tail'
READLINE_POINT=5
skim-file-widget
printf -v quoted '%q' "$PICK"
[[ $READLINE_LINE == "echo $quoted tail" ]] || fail "incorrect widget insertion: $READLINE_LINE"
[[ $(<picker-input) == "$PICK" ]] || fail 'wrong file widget input'
grep -Fxq -- '--tmux=center,75%,40%' picker-args
grep -Fxq -- '--popup-name=skim: files' picker-args

SKIM_COMPLETION_TRIGGER='~~'
_skim_compgen_path() { printf '%s\n' ' two words '; }
COMP_WORDS=(vim 'two~~')
_skim_path_completion vim 'two~~' vim
[[ ${COMPREPLY[0]} == "$quoted " ]] || fail "incorrect path completion: ${COMPREPLY[*]}"
grep -Fxq -- 'two' picker-args
grep -Fxq -- '--popup-name=skim: vim' picker-args

for script in completion.bash generated.bash; do
    unset -f _sk
    complete -r sk
    source "./$script"
    [[ $(complete -p sk) == *'-F _sk sk' ]] || fail "$script did not register sk"
    COMP_WORDS=(sk --print-q)
    COMP_LINE='sk --print-q'
    COMP_POINT=${#COMP_LINE}
    COMP_CWORD=1
    _sk sk --print-q sk
    [[ ${COMPREPLY[*]} == --print-query ]] || fail "$script did not complete --print-query"
done
