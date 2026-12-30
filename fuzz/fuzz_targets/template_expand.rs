#![no_main]

use libfuzzer_sys::fuzz_target;
use regex::Regex;
use skim::printf;

// Fuzzes the placeholder parser for command templates: (template, replstr).
fuzz_target!(|input: (&str, &str)| {
    let (template, replstr) = input;
    let delimiter = Regex::new(" ").unwrap();
    let expand = |template, replstr| printf(template, &delimiter, replstr, &[].iter(), &None, "", "", false);

    let _ = expand(template, replstr);

    // Without an opening brace there is no placeholder, so nothing may change.
    let literal = template.replace('{', "");
    assert_eq!(expand(&literal, "{}"), literal);
});
