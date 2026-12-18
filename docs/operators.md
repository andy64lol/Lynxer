# Operators

Every operator Lynxer has, with the canonical keyword spelling.

## Arithmetic and text

| Operator | Meaning |
| --- | --- |
| `+` | Addition, or `str` / `char` concatenation |
| `-` | Subtraction |
| `*` | Multiplication |
| `/` | Division — always returns a float |
| `%` | Modulo (integers only) |
| `/%` | Floor division (integers only) — the "Lynxer" integer-divide operator |
| `**` | Exponentiation, right-associative |
| unary `-` | Negation |

Notable/non-standard ones: `/%` (floor division), `**` (power), and the full
keyword logic/bit families (`nand`/`nor`/`xor`/`xnor`, `bitnand`/`bitnor`/`bitxnor`,
`bitleft`/`bitright`) — all usable with readable keyword spellings.

`//` is a line comment, never division. Integer division without a fraction is
`/%`.

## Comparison and equality

| Operator | Meaning |
| --- | --- |
| `is` | Equal |
| `isnt` | Not equal |
| `<` `<=` `>` `>=` | Ordering (numbers, or two strings) |

`is` / `isnt` compare any two values, including sentinels and enum variants,
which compare by identity. Ordering applies to numbers and to two strings.

## Boolean logic

| Operator | Meaning |
| --- | --- |
| `and` | Short-circuit AND |
| `or` | Short-circuit OR |
| `not` | Unary NOT |
| `nand` | Logical NAND |
| `nor` | Logical NOR |
| `xor` | Logical XOR |
| `xnor` | Logical XNOR |

`and` / `or` short-circuit. `nand`, `nor`, `xor` and `xnor` evaluate both sides.

## Bitwise and shifts

These require `int64` operands.

| Operator | Meaning |
| --- | --- |
| `bitand` | Bitwise AND |
| `bitor` | Bitwise OR |
| `bitxor` | Bitwise XOR |
| `bitnot` | Bitwise NOT |
| `bitnand` | Bitwise NAND |
| `bitnor` | Bitwise NOR |
| `bitxnor` | Bitwise XNOR |
| `bitleft` | Shift left |
| `bitright` | Shift right |

## Compound assignment

`+=`, `-=`, `*=`, `/=`, `%=`, `**=` and `/%=` are accepted. The result is
validated against the variable's declared type, so `int x = 5; x /= 2;` is an
error rather than a silent truncation.

## Precedence

Lowest to highest:

1. `or` / `nor`
2. `xor` / `xnor`
3. `and` / `nand`
4. `not`
5. equality (`is` / `isnt`) and ordering (`<` `<=` `>` `>=`)
6. `bitor`
7. `bitxor`
8. `bitand`
9. shifts (`bitleft` / `bitright`)
10. `+` `-`
11. `*` `/` `%` `/%`
12. `**` (right-associative)
13. unary (`not`, unary `-`, `bitnot`)
14. postfix and primary

Parenthesise when in doubt: the parser follows this chain exactly.
