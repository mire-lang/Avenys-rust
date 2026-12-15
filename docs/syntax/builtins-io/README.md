# Built-in I/O Primitives

## dasu (Print)

```mire
// Basic print
dasu("Hello World")

// With interpolation
set name = "Alice"
dasu("Hello {name}!")

// Multiple values: bind each expression to a name first
set x = 1
set y = 2
set sum = x + y
dasu("x={x}, y={y}, sum={sum}")

// No newline by default
dasu("Line 1")
dasu("Line 2")  // Same line: "Line 1Line 2"
```

- `dasu(msg :str)` - prints string
- Interpolation: `{var}` substitutes variable
- `{expr}` NOT supported (assign to variable first)
- No automatic newline
- **Flushes after every call**, so output is not held back when stdout is a pipe
  or a file rather than a terminal. A `dasu` interleaved with a write to stderr
  reaches the shared destination in call order.

## ireru (Read Line)

```mire
set input = ireru("Enter name: ")
dasu("You entered: {input}")
```

- `ireru(prompt :str) :str` - prints prompt, reads stdin line
- Returns line without trailing newline
- Blocks until Enter pressed
- **The prompt is flushed after it is written**, so it appears before the read
  starts rather than when the buffer happens to fill

## proc::run::output (Capture Command)

```mire
load kioto

set result = proc::run::output("echo", ["hello"])
dasu(result)  // "hello\n"
```

- `proc::run::output(cmd, args) :str`
- argv-safe, NO shell
- Returns stdout as string
- Stderr not captured (use `output::cwd` for merge)

## proc::run::spawn (Async Process)

```mire
load kioto

set exit = proc::run::spawn("true", [] :vec[str])
// exit is the code the command returned
```

- `proc::run::spawn(cmd, args) :i64`
- Runs the command to completion without capturing its output, and returns its
  exit code
- For a handle whose streams can be read, use `proc::run::create` and
  `proc::wait`

## Explicit Shell

```mire
load kioto

set result = proc::run::output("/bin/sh", ["-c", "echo hello | grep hello"])
```

- There is no `shell` helper: the explicit shell is `/bin/sh -c`, written out
  through `proc::run::output`
- The name of the binary makes the intent visible at the call site
- Use sparingly (security)

## proc::run::output::cwd (With Working Dir)

```mire
load kioto

set result = proc::run::output::cwd("git", ["status"], "/path/to/repo", true)
```

- `proc::run::output::cwd(cmd, args, cwd, merge_err) :str`
- `cwd` - working directory (optional)
- `merge_err` - merge stderr into stdout

## proc::run::last::exit (Exit Code)

```mire
load kioto

proc::run::output("false", [] :vec[str])
set code = proc::run::last::exit()  // 1
```

- `proc::run::last::exit() :i64`
- Returns exit code of last `proc::run::*` call
- Only valid immediately after

## proc::run::read::line (TTY Input)

```mire
load kioto

set answer = proc::run::read::line()  // "y" or "n"
```

- `proc::run::read::line() :str`
- Reads from `/dev/tty` directly
- Returns `"y"` in non-interactive contexts

## Channel I/O

```mire
load kioto

// Create channel
set ch = async::channel::create()

// Send
set sent = async::channel::send(ch, "message")

// Receive into a buffer that has room
set buf = strings::repeat("\0", 16) :str mut
set msg = async::channel::recv(ch, buf, 16)

// Close
async::channel::close(ch)
```

## File I/O (via fs module)

```mire
load kioto

// Read the whole file
set content = fs::read("file.txt")

// Write the file
fs::write("file.txt", "content")

// Open a handle for a file under a root
set root = fs::root::open(".")
set handle = fs::file::open::create(root, "file.txt")
```

- The content of a file is a string, and the reads are binary safe
- There is no separate "bytes" call: a file is read with `fs::read` and
  written with `fs::write`
- `fs::file::open::*` gives a handle that is read or written in pieces, and it
  takes the root the path is resolved against
- `fs::open::create` / `fs::open::append` are the **flag constants** of the
  open calls, not file handles

## Stdio Channels

```mire
load kioto

// Start a process; the i32 is the argc of the child's argv
set child = proc::run::create("cat", [] :vec[str], 1 :i32, 0, 0, 0)

// Wait for it and read the exit code
set code = proc::wait(child)
```

- `proc::run::create` hands back a `Process`; `proc::wait` waits for it and
  returns the exit code
- The streams of a process are read with `proc::stream::input`,
  `proc::stream::output` and `proc::stream::error`, each of which takes the
  process handle

## Printing Patterns

```mire
load mire::str

set result = "done"
set x = 42
set y = 3.5
set flag = true

// Simple
dasu("Done")

// With values
dasu("Result: {result}")

// Multiple lines (manual)
dasu("Line 1\nLine 2")

// Formatted numbers
dasu("Value: " + str::from::i64(x))
dasu("Value: " + str::from::f64(y))
dasu("Flag: " + str::from::bool(flag))
```

## Key Points

1. **`dasu` is the only print primitive** - no `println`
2. **No auto-newline** - add `\n` manually
3. **Interpolation only** - `{var}`, not `{expr}`
4. **`ireru` for input** - blocking line read
5. **proc::run::output for commands** - argv-safe, no shell
6. **Shell is explicit** - write `/bin/sh -c` through `proc::run::output`
