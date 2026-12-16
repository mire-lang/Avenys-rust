# Operators

## Arithmetic

| Operator | Description | Types |
|----------|-------------|-------|
| `+` | Addition | integers, floats |
| `-` | Subtraction | integers, floats |
| `*` | Multiplication | integers, floats |
| `/` | Division | integers (inline, div-by-zero check), floats |
| `%` | Remainder | integers (inline, div-by-zero check) |
| `**` | Power | floats only (`math::pow`) |

### Integer Division

```mire
set a = 10 / 3   // 3 (inline sdiv with zero check)
set b = 10 % 3   // 1 (inline srem with zero check)
// Division by zero -> panic via rt_panic_loc
```

## Float Division

```mire
set a = 10.0 / 3.0   // 3.333... (native fdiv)
set b = 10.0 % 3.0   // 1.0 (native frem, IEEE 754)
```

## Operators of Your Own Types

An operator is not a primitive of the language: it is the call of a method of
a skill. `a + b` is `Add::add(a, b)`, and the `Add` skill is a language item:
the compiler knows it, so a program implements it for its own types without
declaring the skill first.

```mire
pub struct Money {
    amount :i64
}

impl Add for Money {
    fn add: (self other :Money) :Money {
        return Money(self.amount + other.amount)
    }
}

impl Sub for Money {
    fn sub: (self other :Money) :Money {
        return Money(self.amount - other.amount)
    }
}

set a = Money(10)
set b = Money(4)
set sum = a + b          // Money(14)
set difference = a - b   // Money(6)
```

| Operator | Skill | Method |
|----------|-------|--------|
| `+` | `Add` | `add` |
| `-` | `Sub` | `sub` |
| `*` | `Mul` | `mul` |
| `/` | `Div` | `div` |
| `%` | `Rem` | `rem` |
| `&` | `BitAnd` | `bitand` |
| `\|` | `BitOr` | `bitor` |
| `^` | `BitXor` | `bitxor` |
| `<<` | `Shl` | `shl` |
| `>>` | `Shr` | `shr` |

- The implementation takes the receiver and the other operand, and answers
  the result of the operator
- The other operand and the result have the type of the type that implements
  the skill
- The built-in arithmetic of the primitive types does not go through this
  path: `1 + 2` is still an integer addition
- The operator reaches the method of its skill, and not any method of the
  same name: a type may have an inherent `add` method that the `+` does not
  call
- An operator whose other operand does not fit is rejected with
  `Operator '+' of skill 'Add' expects StructNamed("Money") for the other
  operand, got I64`

## Comparison

| Operator | Description |
|----------|-------------|
| `==` | Equal |
| `!=` | Not equal |
| `<` | Less than |
| `<=` | Less or equal |
| `>` | Greater than |
| `>=` | Greater or equal |

```mire
set a = 1 :i64
set b = 2 :i64
set x = 5 :i64

if a == b { dasu("same") }
if x < 10 { dasu("small") }
```

- Result type: `bool`
- Works on integers, floats, strings, bools
- Strings: lexicographic comparison

## Boolean

| Operator | Description |
|----------|-------------|
| `&&` | Logical AND |
| `\|\|` | Logical OR |
| `!` | Logical NOT |

```mire
set a = true :bool
set b = false :bool
set x = 1 :i64
set y = 0 :i64
set flag = false :bool

if a && b { dasu("both") }
if x > 0 || y > 0 { dasu("one") }
if !flag { dasu("not") }
```

- Short-circuit evaluation
- Operands must be `bool`

## Bitwise

| Operator | Description |
|----------|-------------|
| `&` | Bitwise AND |
| `\|` | Bitwise OR |
| `^` | Bitwise XOR |
| `<<` | Left shift |
| `>>` | Right shift (arithmetic) |

```mire
set flags = 0b1010 & 0b1100  // 0b1000 (8)
set x = 1 << 3               // 8
set y = 16 >> 2              // 4
```

- Works on integer types only
- `&` is **bitwise AND**, not reference (see disambiguation below)

## Assignment

| Operator | Description |
|----------|-------------|
| `=` | Assignment (or declaration) |
| `+=` | Add and assign |
| `-=` | Subtract and assign |

```mire
set x = 10 :i64 mut
set x += 5   // x = 15
set x -= 3   // x = 12
```

- Only on mutable bindings
- Equivalent to `set x = x + 5`

## Pipeline

| Operator | Description |
|----------|-------------|
| `=>` | Standard pipeline |
| `=>?` | Safe pipeline (error propagation) |

```mire
load mire::result

fn add3: (x :i64) :i64 { return x + 3 }
fn mul2: (x :i64) :i64 { return x * 2 }
fn succeeding: (x :i64) :result[i64 str] { return ok(x + 1) }

pub fn main: () {
    set result = 5 => add3 => mul2
}

fn safe_value: () :result[i64 str] {
    set safe = 41 =>? succeeding
    return ok(safe)
}
```

- Lowest precedence
- `?=>` is the deprecated spelling of the safe pipeline: it still compiles and
  still works, and the compiler reports it with the warning W0010
- See [Pipeline documentation](../pipeline/README.md)

## Precedence (Highest to Lowest)

1. **Postfix**: `()`, `.`, `[]`
2. **Unary**: `!`, `-`, `&`, `*`
3. **Multiplicative**: `*`, `/`, `%`
4. **Additive**: `+`, `-`
5. **Shift**: `<<`, `>>`
6. **Bitwise AND**: `&`
7. **Bitwise XOR**: `^`
8. **Bitwise OR**: `|`
9. **Comparison**: `<`, `<=`, `>`, `>=`
10. **Equality**: `==`, `!=`
11. **Logical AND**: `&&`
12. **Logical OR**: `\|\|`
13. **Pipeline**: `=>`, `=>?`
14. **Assignment**: `=`, `+=`, `-=`

## Disambiguation: `&` Operator vs Reference

```mire
pub fn main: () {
    // Bitwise AND (operands are integers)
    set a = 0b1010 :i64
    set b = 0b1100 :i64
    set result = a & b

    // Reference (operand is variable, prefix position)
    set x = 5 :i64
    set ref = &x
}

pub fn exclusive: () {
    set y = 5 :i64 mut
    set mut_ref = &mut y
}
```

**Rule**: `&` is bitwise AND in infix position (between two operands). It is reference operator in prefix position (before a single operand).

```mire no-check
// These are bitwise AND:
a & b
x & y & z
(a + b) & c

// These are references:
&x
&mut x
&(x + y)  // Parentheses make it prefix
```

## Multiline Expressions

```mire
set a = 1 :i64
set b = 2 :i64
set c = 3 :i64
set d = 4 :i64

set result = a + b
    + c
    + d
```

- Operator at **end of line** continues expression
- Works for `+`, `-`, `*`, `/`, `%`, `&&`, `\|\|`, `&`, `|`, `^`, `<<`, `>>`
- Not needed for pipeline (`=>`) which already chains
