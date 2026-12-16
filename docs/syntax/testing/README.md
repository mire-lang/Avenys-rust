# Testing

## Test Declaration

```mire
fn add: (a :i64, b :i64) :i64 { return a + b }
fn mul: (a :i64, b :i64) :i64 { return a * b }

@[test]
pub fn test_add: () :bool {
    set result = add(2, 3)
    return result == 5
}

@[test]
@[section("math")]
pub fn test_mul: () :bool {
    return mul(4, 5) == 20
}

@[test]
@[ignore]
pub fn test_pending: () :bool {
    return false  // Not run
}
```

- The `@[test]` attribute marks a test function
- The function returns a boolean: `true` is a pass, `false` is a failure
- A function that returns an integer is read as a boolean too: a value of zero
  is a failure and anything else is a pass
- `@[section("name")]` groups the tests under a name
- `@[ignore]` skips the test

## Test Structure

```mire no-check
// tests/my_test.mire
load mylib::math

@[test]
pub fn test_add: () :bool {
    return math::add(2, 3) == 5
}

@[test]
pub fn test_sub: () :bool {
    return math::sub(10, 4) == 6
}
```

- A test file lives in the `tests/` directory of the project
- It can `load` the dependencies of the project

## Running Tests

```bash
# Via owl (recommended)
owl test

# With options
owl test --verbose       # Show per-test results
owl test --no-run        # Compile only
owl test -j 8            # Parallel (8 jobs)

# Via mire (compiler dev)
mire test
mire test tests/
mire test tests/math.mire
```

`mire test` with no path falls back to `code/main.mire`, `code/main.mr`,
`main.mire` and then `main.mr`.

## Test Output

The default output names the files:

```
[path]
  tests/math/mod.mire ... ok
  tests/strings/mod.mire ... FAILED
      1 assertion(s) failed

test result:
Ok: 12 - Passed: 11 - Failed: 1 - Filtered Out: 0
Total: 12
```

With `--verbose`, every test is named:

```
  [math]
  [PASS] test_add
  [SKIP] test_pending
  [FAIL] test_div
```

- `[PASS]` / `[FAIL]` / `[SKIP]`
- A summary at the end
- A file that fails is reported as `FAILED`, with the number of assertions
  that failed

## Assertions

```mire
fn add: (a :i64, b :i64) :i64 { return a + b }

@[test]
pub fn test_assertions: () :bool {
    // Manual check
    if add(2, 3) != 5 {
        return false
    }
    return true
}
```

- A test body has no built-in assertion. It returns a boolean, and the
  `if` + `return false` form is the plain way to write one
- The `assert!` macro comes from the `[macros]` section of the `owl.toml` of
  the project. A file that is compiled on its own, with no manifest around it,
  has no macro at all: `assert!(...)` is then rejected with
  `no macro named 'assert'`
- `dbg!` is useful for debugging test values, and it comes from the same
  place

## Test Discovery

- Every `@[test]` function of the files the runner is given
- The name of the file does not matter
- The functions can live in any module

## Parallel Execution

```bash
owl test -j 8   # 8 parallel jobs
```

- Each test file is compiled separately
- The files run in parallel up to `-j N`

## Filtering

```bash
// The sections are reported, and there is no flag that runs only one of them
@[test][section("slow")]
pub fn test_heavy: () :bool { ... }
```

## Best Practices

1. **One assertion per test** - easier debugging
2. **Descriptive names** - `test_add_positive_numbers`
3. **Use sections** - group related tests
4. **Ignore flaky tests** - `@[ignore]` with issue reference
5. **Test edge cases** - zero, empty, max values
6. **Test error paths** - invalid input, missing files

A test function is named with a phrase, and a phrase is written with
underscores: the name says what the test checks, and it is not a name a
program calls. The functions of the API carry `::` between their parts
instead, because they say which namespace they belong to.
