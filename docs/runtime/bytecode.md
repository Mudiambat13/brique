# Bytecode and VM (format version 1)

## `.bbc` container

All integers little-endian.

```
"BQBC"  u16 version(=1)  u16 reserved(=0)
u32 const_count   { u8 tag(=1 string)  u32 len  utf8 bytes }*
u32 func_count    { u32 name_len name · u32 arity · u32 local_count
                    u32 code_len code · u32 line_count { u32 offset · u32 line }* }*
```

Function 0 is the entry point and must have arity 0. Trailing bytes, unknown
versions, non-zero reserved field, bad UTF-8 and lengths that exceed the
remaining input are rejected.

## Instructions

`opcode  operands` — jumps use absolute code offsets.

| Op | Code | Operands | Stack effect |
|---|---|---|---|
| PUSH_INT | 01 | i64 | → v |
| PUSH_BOOL | 02 | u8 (0/1) | → v |
| PUSH_STRING | 03 | u32 const index | → v |
| LOAD_LOCAL / STORE_LOCAL | 10 / 11 | u32 slot | → v / v → |
| DUP / POP | 12 / 13 | | v → v v / v → |
| ADD SUB MUL DIV REM | 20–24 | | a b → r (checked) |
| NEG | 25 | | a → r (checked) |
| CONCAT | 26 | | s1 s2 → s |
| EQ NE LT LE GT GE | 30–35 | | a b → Bool |
| NOT | 36 | | b → Bool |
| JUMP | 40 | u32 target | |
| JUMP_IF_FALSE / JUMP_IF_TRUE | 41 / 42 | u32 target | b → |
| PRINT | 50 | | v → (writes line) |
| HALT | FF | | |

Deviation from the master spec's initial list: `AND`/`OR` are compiled to
`DUP` + conditional jump so that `&&`/`||` short-circuit, and `CONCAT`/`NEG`
were added. `CALL`, `RETURN`, `ALLOC`, `LOAD_FIELD`, `STORE_FIELD` and
`PUSH_FLOAT` arrive with functions (0.3.0), structs and floats (0.4.0).

## Verification

Before execution: all instructions decode; constant and local indices are in
range; jump targets are instruction boundaries; stack depth never underflows,
never exceeds 1024, and is identical on every path into a join point; control
cannot run past the end of the code. Value *types* are not verified; the VM
checks them dynamically and returns a runtime error.

## Loop code shape

```
while:   top: <cond>  JUMP_IF_FALSE end  <body>  JUMP top  end:
loop:    top: <body>  JUMP top  end:
break    JUMP end        continue    JUMP top
```

Statements always start and end with an empty operand stack, so jumps from
`break`/`continue` and the back-edge arrive at consistent depth 0; the verifier's
join-point check would reject any compiler bug that broke this. Code after a
loop that can never exit is unreachable and is accepted.

## VM limits

Default: 1,000,000,000 instructions per run; 16 MiB per string value.
