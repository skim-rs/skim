# skim key bindings for nushell
#
# - $env.SKIM_TMUX_OPTS
# - $env.SKIM_CTRL_T_COMMAND
# - $env.SKIM_CTRL_T_OPTS
# - $env.SKIM_CTRL_R_OPTS
# - $env.SKIM_ALT_C_COMMAND
# - $env.SKIM_ALT_C_OPTS

# Run sk with the given SKIM_DEFAULT_OPTIONS and arguments, and return its raw output.
# The items are the output of `command`, or the input if `command` is null.
# `^sk` skips the `sk` command of nu_plugin_skim. The output is empty if nothing was selected.
def --wrapped __skimcmd [name: string, options: list<any>, command: any, ...args: string]: any -> string {
  let input = $in
  let popup = if ($env.SKIM_TMUX_OPTS? | is-not-empty) {
    [$"--tmux=($env.SKIM_TMUX_OPTS)" $"--popup-name=skim: ($name)"]
  } else if $"($env.SKIM_TMUX?)" == '1' {
    [$"--tmux=center,($env.SKIM_TMUX_HEIGHT? | default -e '40%')" $"--popup-name=skim: ($name)"]
  } else {
    []
  }
  let args = $popup ++ $args
  with-env { SKIM_DEFAULT_OPTIONS: ($options | compact --empty | str join ' ') } {
    try {
      if $command == null {
        $input | ^sk ...$args
      } else if $nu.os-info.name == 'windows' {
        ^sk ...$args $"--cmd=($command)"
      } else {
        # The pipe is in `sh` so that only the exit code of sk counts.
        ^sh -c 'command=$1; shift; eval "$command" | sk "$@"' sh $command ...$args
      }
    } catch {|err|
      # 1: no match, 130: cancelled
      if $err.exit_code? not-in [1 130] { error make $err }
      ''
    }
  }
}

# Default command listing the paths below the current directory, without the hidden ones.
# It runs in `sh`, or in `cmd` on Windows.
def __skim_list_command [find_expression: string, dir_flags: string]: nothing -> string {
  if $nu.os-info.name == 'windows' { return $"dir /s /b ($dir_flags)" }
  $"command find -L . -mindepth 1 \\\( -path '*/\\.*' -o -fstype 'sysfs' -o -fstype 'devfs' -o -fstype 'devtmpfs' -o -fstype 'proc' \\\) -prune ($find_expression) 2> /dev/null | cut -b3-"
}

# Insert the selected files and folders at the cursor
def skim-file-widget [] {
  let command = $env.SKIM_CTRL_T_COMMAND? | default -e (__skim_list_command '-o -type f -print -o -type d -print -o -type l -print' '')
  let options = ['--reverse' $env.SKIM_DEFAULT_OPTIONS? $env.SKIM_CTRL_T_OPTS?]
  let selected = __skimcmd files $options $command --multi | lines
  if ($selected | is-not-empty) {
    # `to nuon` quotes the paths, so that nushell does not evaluate them.
    commandline edit --insert ($selected | each {|path| $"($path | to nuon) " } | str join)
  }
}

# Replace the command line with an entry of the history
def skim-history-widget [] {
  let options = [$env.SKIM_DEFAULT_OPTIONS? '--bind=ctrl-r:toggle-sort' $env.SKIM_CTRL_R_OPTS?]
  let selected = history
    | get command
    | reverse
    | uniq
    | str join (char nul)
    | __skimcmd 'command history' $options null --no-multi --read0 --multiline --print0 $"--query=(commandline)"
    | split row (char nul)
    | first
  if ($selected | is-not-empty) {
    commandline edit --replace $selected
  }
}

# Change to the selected directory
def --env skim-cd-widget [] {
  let command = $env.SKIM_ALT_C_COMMAND? | default -e (__skim_list_command '-o -type d -print' '/a:d-h')
  let options = ['--reverse' $env.SKIM_DEFAULT_OPTIONS? $env.SKIM_ALT_C_OPTS?]
  let selected = __skimcmd directories $options $command --no-multi | lines
  if ($selected | is-not-empty) {
    cd ($env.PWD | path join ($selected | first))
  }
}

$env.config.keybindings = (
  $env.config.keybindings
  | where {|binding| $binding.name? not-in [skim_files skim_history skim_directories] }
  | append (
    [
      [name modifier keycode command];
      [skim_files control char_t skim-file-widget]
      [skim_history control char_r skim-history-widget]
      [skim_directories alt char_c skim-cd-widget]
    ]
    | each {|binding|
      {
        name: $binding.name
        modifier: $binding.modifier
        keycode: $binding.keycode
        mode: [emacs vi_normal vi_insert]
        event: { send: executehostcommand cmd: $binding.command }
      }
    }
  )
)
