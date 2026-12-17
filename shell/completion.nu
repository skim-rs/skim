module completions {

  def "nu-complete sk tiebreak" [] {
    [ "score" "-score" "begin" "-begin" "end" "-end" "length" "-length" "index" "-index" "pathname" "-pathname" ]
  }

  def "nu-complete sk algorithm" [] {
    [ "arinae" "clangd" "fzy" "skim_v2" ]
  }

  def "nu-complete sk case" [] {
    [ "respect" "ignore" "smart" ]
  }

  def "nu-complete sk scheme" [] {
    [ "default" "path" "history" ]
  }

  def "nu-complete sk layout" [] {
    [ "default" "reverse" "reverse-list" ]
  }

  def "nu-complete sk border" [] {
    [ "force-off" "none" "plain" "rounded" "double" "thick" "light-double-dashed" "heavy-double-dashed" "light-triple-dashed" "heavy-triple-dashed" "light-quadruple-dashed" "heavy-quadruple-dashed" "quadrant-inside" "quadrant-outside" ]
  }

  def "nu-complete sk shell" [] {
    [ "bash" "elvish" "fish" "nushell" "power-shell" "zsh" ]
  }

  def "nu-complete sk flags" [] {
    [ "no-preview-pty" "show-score" "show-index" "single-reader" "single-matcher" ]
  }

  # Fuzzy Finder in rust!
  export extern sk [
    --tac                     # Show results in reverse order
    --min-query-length: string # Minimum query length to start showing results
    --no-sort                 # Do not sort the results
    --tiebreak(-t): string@"nu-complete sk tiebreak" # Comma-separated list of sort criteria to apply when the scores are tied.
    --nth(-n): string         # Fields to be matched
    --with-nth: string        # Fields to be transformed
    --hide-nth: string        # Fields to hide from display while keeping them searchable
    --delimiter(-d): string   # Delimiter between fields
    --exact(-e)               # Run in exact mode
    --regex                   # Start in regex mode instead of fuzzy-match
    --algo: string@"nu-complete sk algorithm" # Fuzzy matching algorithm
    --case: string@"nu-complete sk case" # Case sensitivity
    --ignore-case             # Case-insensitive match, alias for --case=ignore
    --no-ignore-case          # Case-sensitive match, alias for --case=respect
    --smart-case              # Smart-case match, alias for --case=smart
    --typos: string           # Enable typo-tolerant matching
    --no-typos                # Disable typo-tolerant matching
    --normalize               # Normalize unicode characters
    --literal                 # Do not normalize unicode characters (default), overrides --normalize
    --split-match: string     # Enable split matching and set delimiter
    --last-match              # Prefer the last equally scoring match with the Arinae algorithm
    --scheme: string@"nu-complete sk scheme" # Matching preset: default, path (prefer the last path component), or history (prefer input order)
    --bind(-b): string        # Comma-separated key, event, and action bindings
    --multi(-m)               # Enable multiple selection
    --no-multi                # Disable multiple selection
    --no-mouse                # Disable mouse
    --cmd(-c): string         # Command to invoke dynamically in interactive mode
    --interactive(-i)         # Start skim in interactive mode
    -I: string                # Replace replstr with the selected item in commands
    --color: string           # Set color theme
    --highlight-line          # Highlight the entire current line, not just the text
    --no-hscroll              # Disable horizontal scroll
    --keep-right              # Keep the right end of the line visible on overflow
    --skip-to-pattern: string # Show the matched pattern at the line start
    --no-clear-if-empty       # Do not clear previous line if the command returns an empty result
    --no-clear-start          # Keep previous items while a reload command starts
    --no-clear                # Do not clear screen on exit
    --show-cmd-error          # Show error message if command fails
    --cycle                   # Cycle the results by wrapping around when scrolling
    --disabled                # Disable matching entirely
    --scroll-off: string      # Number of lines to keep above or below the cursor when scrolling
    --disable-pattern: string # Disable items based on this regex pattern
    --layout: string@"nu-complete sk layout" # Set layout
    --reverse                 # Shorthand for reverse layout
    --height: string          # Height of skim's window
    --no-height               # Disable height (force full screen)
    --min-height: string      # Minimum height of skim's window as a non-negative row count
    --margin: string          # Screen margin
    --prompt(-p): string      # Set prompt
    --cmd-prompt: string      # Set prompt in command mode
    --selector: string        # Set selected item icon
    --multi-selector: string  # Set multi-selected item icon
    --ansi                    # Parse ANSI color codes in input strings
    --tabstop: string         # Number of spaces that make up a tab
    --ellipsis: string        # The characters used to display truncated lines
    --info: string            # Set matching result count display position
    --no-info                 # Alias for --info=hidden
    --inline-info             # Alias for --info=inline
    --spinner: string         # Characters of the spinner animation, one frame per character
    --no-spinner              # Hide the spinner, alias for --spinner=''
    --ghost: string           # Ghost text to display when the query is empty
    --no-color                # Disable colors, alias for --color=bw
    --header: string          # Set header, displayed next to the info
    --header-lines: string    # Number of lines of the input treated as header
    --separator: string       # Draw a repeating horizontal separator on the status line
    --no-separator            # Disable the horizontal separator
    --border: string@"nu-complete sk border" # Draw borders around the UI components
    --border-no-collapse      # Do not collapse adjacent borders into a shared row or column
    --no-border               # Disables all borders, including in tmux/zellij popups
    --wrap                    # Wrap items in the item list
    --multiline: string       # Split item text into multiple display lines at the given separator character defaults to \n if read0 is set, and \\n if not (matching literal \n in text)
    --no-multi-line           # Disable multi-line display of items, overrides --multiline
    --scrollbar: string       # Set scrollbar style for the item list
    --no-scrollbar            # Disable the scrollbar in the item list
    --history: string         # History file
    --history-size: string    # Maximum number of query history entries to keep
    --cmd-history: string     # Command history file
    --cmd-history-size: string # Maximum number of query history entries to keep
    --preview: string         # Preview command
    --preview-window: string  # Preview window layout
    --preview-label: string   # Label to print on the border of the preview window
    --query(-q): string       # Initial query
    --cmd-query: string       # Initial query in interactive mode
    --read0                   # Read input delimited by ASCII NUL(\0) characters
    --print0                  # Print output delimited by ASCII NUL(\0) characters
    --print-query             # Print the query as the first line
    --print-cmd               # Print the command as the first line (after print-query)
    --print-score             # Print the score after each item
    --print-header            # Print the header before the items (after print-query and print-cmd)
    --print-current           # Print the current (highlighted) item as the first line (after print-header)
    --output-format: string   # Set the output format If set, overrides all print_ options Will be expanded the same way as preview or commands
    --no-strip-ansi           # Print the ANSI codes, making the output exactly match the input even when --ansi is on
    --select-1(-1)            # Do not enter the TUI if the query passed in -q matches only one item and return it
    --exit-0(-0)              # Do not enter the TUI if the query passed in -q does not match any item
    --sync                    # Synchronous search for multi-staged filtering
    --pre-select-n: string    # Pre-select the first n items in multi-selection mode
    --pre-select-pat: string  # Pre-select the matched items in multi-selection mode
    --pre-select-items: string # Pre-select the items separated by newline character
    --pre-select-file: string # Pre-select the items read from this file
    --filter(-f): string      # Query for filter mode
    --shell: string@"nu-complete sk shell" # Generate shell completion script
    --shell-bindings          # Generate shell key bindings - only for bash, zsh and fish
    --man                     # Generate man page and output it to stdout
    --listen: string          # Run an IPC socket with optional name (defaults to sk)
    --remote: string          # Send commands to an IPC socket with optional name (defaults to sk)
    --popup: string           # Run in a tmux or zellij popup
    --__popup-protocol
    --popup-name: string      # Name of the popup pane (Zellij) / title of the popup (tmux)
    --log-level: string       # Set the log level
    --log-file: string        # Pipe log output to a file
    --flags: string@"nu-complete sk flags" # Feature flags
    --threads: string         # Number of matcher threads to use, 0 for all threads the reader does not use (default: 2/3 of the available threads)
    --extended(-x)
    --hscroll-off: string
    --filepath-word
    --jump-labels: string
    --no-bold
    --tail: string
    --style: string
    --padding: string
    --border-label-pos: string
    --wrap-sign: string
    --raw
    --track
    --gap: string
    --gap-line: string
    --freeze-left: string
    --freeze-right: string
    --gutter: string
    --gutter-raw: string
    --marker-multi-line: string
    --list-border: string
    --list-label: string
    --list-label-pos: string
    --no-input
    --info-command: string
    --input-border: string
    --input-label: string
    --input-label-pos: string
    --preview-label-pos: string
    --header-first
    --header-border: string
    --header-lines-border: string
    --footer: string
    --footer-border: string
    --footer-label: string
    --footer-label-pos: string
    --with-shell: string
    --expect: string          # Accepted for compatibility; has no effect. Use --bind 'KEY:accept(KEY)' instead
    --help(-h)                # Print help (see more with '--help')
    --version(-V)             # Print version
  ]

}

export use completions *
