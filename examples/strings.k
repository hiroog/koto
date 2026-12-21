// String literals of several lines: `"""`. Expected output in comments. Runs the same under JIT and as an exe.
extern fn strlen(s: *u8) -> i64;
extern fn strcmp(a: *u8, b: *u8) -> i32;

static poem: *u8 = """
    one
      two

    "three" \"""\t\x41\\
    """;

fn main() -> i64 {
    // the indentation of the closing quotes is removed; no newline after the last line
    print(strcmp(poem, "one\n  two\n\n\"three\" \"\"\"\tA\\"));     // 0
    print(strlen(poem));                            // 25
    let s = """
        a
        b
        """;
    print(strlen(s)); print(s[1]);                  // 3 10
    // a blank last line keeps the final newline
    print(strcmp("""
        a

        """, "a\n"));                               // 0
    print(strlen("""
"""));                                              // 0
    print(strcmp("""
        // not a comment { ( 日本語
        """, "// not a comment { ( 日本語"));        // 0
    0
}
