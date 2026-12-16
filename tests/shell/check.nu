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
