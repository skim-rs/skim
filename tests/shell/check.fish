function fail
    printf '%s\n' $argv >&2
    exit 1
end

source ./bindings.fish; or fail 'could not load bindings'
skim_key_bindings; or fail 'could not install bindings'
bind \ct | string match -q '*skim-file-widget'; or fail 'missing file widget'
bind \cr | string match -q '*skim-history-widget'; or fail 'missing history widget'
bind \ec | string match -q '*skim-cd-widget'; or fail 'missing directory widget'

# Record edits to the command line without starting a terminal reader.
function commandline
    switch $argv[1]
        case -t
            if test (count $argv) -eq 1
                printf '%s\n' "$TOKEN"
            else
                echo clear >> edits
            end
        case -it
            printf '%s' $argv[3] >> edits
        case -f
            return 0
        case '*'
            fail "unexpected commandline arguments: $argv"
    end
end
function sk
    printf '%s\n' $argv > picker-args
    cat > picker-input
    if test -n "$PICK"
        printf '%s\n' "$PICK"
    else
        return 130
    end
end
set -gx SKIM_TMUX_OPTS 'center, 75%,40%'
set -gx SKIM_CTRL_T_COMMAND "printf '%s\\n' 'two words'"
set -g PICK 'two words'
set -g TOKEN 'a\"b'
skim-file-widget
string match -q -- 'clear' < edits; or fail 'widget did not clear the token'
grep -Fxq -- (string escape -- "$PICK")' ' edits; or fail 'widget did not insert the escaped selection'
grep -Fxq -- '--tmux=center, 75%,40%' picker-args; or fail 'wrong popup spec'
grep -Fxq -- '--popup-name=skim: files' picker-args; or fail 'wrong popup name'
grep -Fxq -- 'a"b' picker-args; or fail 'wrong query'
grep -Fxq -- "$PICK" picker-input; or fail 'wrong picker input'
rm edits
set PICK ''
set TOKEN ''
skim-file-widget
test ! -e edits; or fail 'cancelled picker edited the command line'
grep -Fxq -- '--query' picker-args; or fail 'empty query lost its option'
tail -n 1 picker-args | grep -qx ''; or fail 'empty query lost its value'
functions -e commandline sk

for script in completion.fish generated.fish
    complete -e -c sk
    source ./$script; or fail "could not load $script"
    complete -C 'sk --print-q' | string match -q -- '--print-query*'; or fail "$script did not complete --print-query"
end
