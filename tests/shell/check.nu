# Source at parse time so Nushell loads the extern signatures.
do {
    source completion.nu
    if ('print-query' not-in (scope commands | where name == sk | first | get signatures.any.parameter_name)) {
        error make {msg: 'completion.nu did not register the --print-query switch'}
    }
}
do {
    source generated.nu
    if ('print-query' not-in (scope commands | where name == sk | first | get signatures.any.parameter_name)) {
        error make {msg: 'generated.nu did not register the --print-query switch'}
    }
}
source bindings.nu
for binding in [[key command]; [char_t skim-file-widget] [char_r skim-history-widget] [char_c skim-cd-widget]] {
    if ($env.config.keybindings | where keycode == $binding.key and event.cmd? == $binding.command | length) != 1 {
        error make {msg: $'missing ($binding.command)'}
    }
}

# Record the picker arguments, options and input without starting a terminal picker.
mkdir bin
'#!/bin/sh
printf "%s\n" "$@" > picker-args
printf "%s\n" "$SKIM_DEFAULT_OPTIONS" > picker-options
cat > picker-input
test "$PICK" || exit 130
printf -- "$PICK"
' | save bin/sk
^chmod +x bin/sk
$env.PATH = ($env.PATH | prepend ($env.PWD | path join bin))
$env.SKIM_TMUX_OPTS = 'center, 75%,40%'
$env.SKIM_DEFAULT_OPTIONS = '--no-sort'
$env.SKIM_CTRL_T_OPTS = '--exact'

def check [expected: any, actual: any, message: string] {
    if $actual != $expected { error make {msg: $'($message): expected ($expected), got ($actual)'} }
}

$env.SKIM_CTRL_T_COMMAND = 'printf "%s\n" "{q} $SESSION_VAR"; exit 1'
$env.SESSION_VAR = 'a|b'
$env.PICK = 'two words\na$b(1)\nsay "hi"\n'
commandline edit --replace 'ls  | length'
commandline set-cursor 3
skim-file-widget
check r#'ls "two words" "a$b(1)" "say \"hi\""  | length'# (commandline) 'wrong files inserted'
check ['--tmux=center, 75%,40%' '--popup-name=skim: files' '--multi'] (open picker-args | lines) 'wrong file picker arguments'
check '{q} a|b' (open picker-input | str trim) 'wrong file picker input'
check '--reverse --no-sort --exact' (open picker-options | str trim) 'wrong file picker options'

$env.PICK = ''
skim-file-widget
skim-history-widget
check r#'ls "two words" "a$b(1)" "say \"hi\""  | length'# (commandline) 'cancelled picker edited the command line'
check '--query=ls "two words" "a$b(1)" "say \"hi\""  | length' (open picker-args | lines | last) 'wrong history query'

$env.PICK = 'def two [] {\n  2\n}\0'
skim-history-widget
check "def two [] {\n  2\n}" (commandline) 'wrong history entry'

let start = $env.PWD
$env.PICK = ''
skim-cd-widget
check $start $env.PWD 'cancelled picker changed the directory'
mkdir '-' .hidden
$env.PICK = '-\n'
skim-cd-widget
check ($start | path join '-') $env.PWD 'wrong directory'
check ['-'] (open ../picker-input | lines | where $it in ['-' .hidden]) 'wrong default directories'
