" Run from the repository root: vim -Nu NONE -i NONE -n -es -V1 -S tests/vim.vim
let s:bin = tempname()
call mkdir(s:bin)
try
  call writefile(['#!/bin/sh', 'test -z "${ZELLIJ+x}" || exit 2', 'printf "%s\n" "$@" > "$SKIM_TEST_ARGS"', 'head -n 1'], s:bin.'/sk')
  call writefile(['#!/bin/sh', 'echo tmux 3.10'], s:bin.'/tmux')
  call setfperm(s:bin.'/sk', 'rwx------')
  call setfperm(s:bin.'/tmux', 'rwx------')
  let $PATH = s:bin.':'.$PATH
  let $TMUX = 'test'
  let $ZELLIJ = 'test'
  let $SKIM_TEST_ARGS = s:bin.'/args'
  source plugin/skim.vim
  call assert_equal(2, exists(':SK'))
  call assert_equal('sk', skim#exec())

  function! SaveSelection(lines)
    let g:selection = a:lines
  endfunction
  for [layout, expected] in [['-p80%,60%', 'center,80%,60%'], ['-d40%', 'bottom,40%'], ['left,30%', 'left,30%']]
    let opts = skim#wrap('test', {'source': ['one', 'two'], 'options': ['--multi'], 'tmux': layout, 'sink*': function('SaveSelection')})
    call assert_equal('test', opts.name)
    call assert_equal(['one'], skim#run(opts))
    call assert_equal(['one'], g:selection)
    call assert_true(index(readfile($SKIM_TEST_ARGS), '--tmux='.expected) >= 0)
    call assert_true(index(readfile($SKIM_TEST_ARGS), '--multi') >= 0)
  endfor
catch
  call add(v:errors, v:exception.' at '.v:throwpoint)
finally
  call delete(s:bin, 'rf')
endtry
if !empty(v:errors)
  for error in v:errors
    echomsg error
  endfor
  cquit
endif
quit
