# Bytecode and VM (format version 18)

## `.bbc` container

All integers little-endian.

```
"BQBC"  u16 version(=18)  u16 reserved(=0)
u32 global_count  (at most 65,536)
u32 const_count   { u8 tag(=1 string)  u32 len  utf8 bytes }*
u32 extern_count  { u8 has_lib [u32 len lib] · u32 len name · u8 nparams ·
                    u8 param_type* · u8 ret_type }*      (types: Int 0, Int32 1, Float 2, Unit 3)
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
| PUSH_UNIT | 04 | | → unit |
| PUSH_FLOAT | 05 | f64 (8 bytes LE) | → v |
| LOAD_LOCAL / STORE_LOCAL | 10 / 11 | u32 slot | → v / v → |
| LOAD_GLOBAL / STORE_GLOBAL | 14 / 15 | u32 global | → v / v → |
| SWAP_GLOBAL | 16 | u32 global · u32 slot | exchanges the two, no stack effect |
| DUP / POP | 12 / 13 | | v → v v / v → |
| ADD SUB MUL DIV REM | 20–24 | | a b → r (checked) |
| NEG | 25 | | a → r (checked) |
| FADD FSUB FMUL FDIV FREM | 27–2B | | a b → r (IEEE 754, never errors) |
| FNEG | 2C | | a → r |
| CONCAT | 26 | | s1 s2 → s |
| EQ NE LT LE GT GE | 30–35 | | a b → Bool (`EQ`/`NE` also compare floats per IEEE 754) |
| FLT FLE FGT FGE | 38–3B | | a b → Bool |
| NOT | 36 | | b → Bool |
| JUMP | 40 | u32 target | |
| JUMP_IF_FALSE / JUMP_IF_TRUE | 41 / 42 | u32 target | b → |
| PRINT | 50 | | v → (writes line) |
| TRAP | 52 | | aborts: unreachable code was reached |
| CALL | 60 | u32 function index | a₀ … aₙ₋₁ → result |
| RETURN | 61 | | result → (back to caller) |
| INT_TO_FLOAT | 70 | | Int → Float |
| FLOAT_TO_INT | 71 | | Float → Int (truncates; NaN/out of range is a runtime error) |
| NEW_LIST | 80 | | → list (empty) |
| LIST_APPEND | 81 | | list v → list′ (builds literals) |
| MAKE_TUPLE | 82 | u8 n (2–255) | v₁ … vₙ → tuple |
| LIST_GET | 83 | | list i → v (runtime error if `i` outside `0..len`) |
| TUPLE_GET | 84 | u8 k | tuple → vₖ |
| LIST_LEN | 85 | | list → Int |
| NEW_MAP | 144 | | → Map (empty) |
| NEW_SET | 145 | | → Set (empty) |
| MAP_INSERT | 146 | | map k v → map |
| SET_INSERT | 147 | | set v → set |
| MAP_GET | 148 | | map k → v (KeyNotFound if absent) |
| HAS | 149 | | c k → Bool |
| KEYS | 150 | | c → List (ascending) |
| VALUES | 151 | | map → List (in key order) |
| MAP_SET | 152 | u32 slot | k v → (in place) |
| SET_ADD | 153 | u32 slot | v → (in place) |
| REMOVE | 154 | u32 slot | k → (in place) |
| LIST_LEN also accepts maps and sets | | | |
| LIST_PUSH | 86 | u32 slot | v → (appends to the list in that local, in place) |
| LIST_SET | 87 | u32 slot | i v → (replaces an element of the list in that local) |
| MAKE_STRUCT | 88 | u32 def, u8 n | v₁ … vₙ → struct (`n` = field count of struct `def`) |
| FIELD_SET | 89 | u32 slot, u8 k | v → (sets field `k` of the struct in that local, in place) |
| MAKE_VARIANT | 8A | u32 enum, u8 variant, u8 n | v₁ … vₙ → enum value (`n` = payload size of that variant) |
| IS_VARIANT | 8B | u8 variant | enum → Bool |
| UNWRAP | 8C | | result or option → value of `Ok` / `Some`; on `Err` / `None` raises the run-time error `Unwrap` |
| HALT | FF | | |
| INC_LOCAL | A0 | u32 slot, i32 delta | (adds `delta` to an Int local, checked) |
| ADD_IMM / SUB_IMM / MUL_IMM | A1 / A2 / A3 | i64 | int → int |
| DIV_IMM / REM_IMM | A4 / A5 | i64 (never 0) | int → int |
| SPAWN | B0 | u32 function index | a₀ … aₙ₋₁ → task handle (creates a task; it starts later) |
| AWAIT | B1 | | task handle → result (suspends until the task is done) |
| YIELD | B2 | | → Unit (lets other tasks run) |
| CALL_EXTERN | AF | u32 extern index | a₀ … aₙ₋₁ → result (calls C; the VM refuses unless `Limits::allow_ffi`) |
| IO | AE | u8 function | like STR for input/output: ReadLine 0 (0 args), ReadFile 1, WriteFile 2, AppendFile 3 (all four push a `Result`; `Ok` holds Unit for the last two), FileExists 4 (pushes Bool), ListDir 5, CreateDir 6, RemoveFile 7, RemoveDir 8, Rename 9, CopyFile 10, IsDir 11, FileSize 12, PathJoin 13, PathName 14, PathParent 15, PathExtension 16, Args 17, EnvVar 18, RunCommand 19, Exit 20, OsName 21, Now 22, Clock 23, Sleep 24, FormatDate 25, ParseDate 26, DateParts 27, Random 28, RandomInt 29, TcpConnect 30, TcpListen 31, TcpAccept 32, TcpRead 33, TcpReadLine 34, TcpWrite 35, UdpOpen 36, UdpSend 37, UdpReceive 38, Close 39, LocalPort 40, SetTimeout 41, HttpGet 42, HttpRequest 43, HttpRead 44, HttpReply 45, UrlParse 46, UrlEncode 47, UrlDecode 48, UrlQuery 49, PasswordHash 50, PasswordCheck 51, SecretToken 52, HttpSendFile 53, Sha256 54, RemoteAddress 55, SqliteOpen 56, HttpReceive 57, ImageClean 58, ImageResize 59, TlsListen 60, RunCommandInput 61, StartCommand 62, WriteInput 63, CloseInput 64, ReadOutput 65, WaitCommand 66, KillCommand 67, IsRunning 68, ZoneOffset 69, LocalZone 70, FormatDateIn 71, StartWorker 72, SendMessage 73, ReceiveMessage 74, WaitWorker 75, TotpCode 76. EnvVar pushes an `Option`. The VM refuses those that need `allow_fs`, `allow_env`, `allow_run` or `allow_net` |
| MATH | AD | u8 function | like STR for math: AbsInt 0, AbsFloat 1, Sqrt 2, Pow 3, Floor 4, Ceil 5, Round 6, MinInt 7, MaxInt 8, MinFloat 9, MaxFloat 10, Sin 11, Cos 12, Tan 13, Ln 14, Exp 15, Asin 16, Acos 17, Atan 18, Atan2 19, Log10 20, Log2 21 |
| NUM | B3 | u8 function | like STR for the other numeric types: 0–5 check that an `Int` fits `Int8`, `Int16`, `Int32`, `UInt8`, `UInt16`, `UInt32`; 6 Int→UInt, 7 UInt→Int, 8 UInt→Float, 9 Float→UInt, 10 Float→Float32, 11 Float32→Float, 12 Char→Int, 13 Int→Char, 14 negate Float32; 15–23 `+ - * / % < <= > >=` on UInt; 24–32 the same on Float32; 33–36 `< <= > >=` on Char |
| PUSH_UINT | B4 | u64 (8 bytes LE) | → v |
| MAKE_CLOSURE | B5 | u32 function index, u8 n | v₁ … vₙ → closure |
| IO_START | B7 | u8 function | like `IO`, for a function that waits: a₀ … aₙ₋₁ → task handle, which ends with the result. Only functions for which `IoFn::can_wait` is true |
| JSON | B8 | u8 function · u32 enum index | like STR for JSON: Parse 0, Text 1, Pretty 2, Get 3, Bool 4, Int 5, Float 6, String 7, List 8, SqliteQuery 9, SqliteRun 10 (both take 3 arguments and push a `Result`). The enum is `Json`, and the verifier checks its variants |
| TASK | BA | function | task → `Bool`: 0 `cancel`, 1 `is_done`, 2 `is_cancelled` |
| ATTEMPT | B9 | | closure → `Ok` of its value, or `Err` with the message of the run-time error that stopped it. Neither `exit` nor the instruction limit is an error for it |
| CALL_VALUE | B6 | u8 n | closure, a₀ … aₙ₋₁ → result |
| LIST | AC | u8 function | like STR for lists: Sort 0, Reverse 1, SumInt 2, SumFloat 3, MinInt 4, MaxInt 5, MinFloat 6, MaxFloat 7, Range 8, Slice 9, SortBy 10 (the list, then the keys), Unique 11, Flatten 12, Zip 13 |
| STR | AB | u8 function | pops the function's arguments (first one deepest), pushes the result: Len 0, Contains 1, StartsWith 2, EndsWith 3, Find 4, Substr 5, ToUpper 6, ToLower 7, Trim 8, Replace 9, Split 10, Join 11, IntToStr 12, FloatToStr 13, BoolToStr 14, ParseInt 15 (pushes a `Result`), IsInt 16, chars 17, bytes 18, from_chars 19, fixed 20, pad_left 21, pad_right 22, repeat 23 |
| ASSERT_FAIL | AA | u32 const | (raises the run-time error `AssertionFailed` with the string constant as message; emitted after `JUMP_IF_TRUE ok` by `assert`) |
| JUMP_IF_NOT_LT / LE / GT / GE | A6 / A7 / A8 / A9 | u32 target | a b → (jumps if the comparison is false) |

Opcodes A0–A9 are *fused* instructions produced only by the optimizer
(`brique-compiler/src/opt.rs`); the plain compiler never emits them. They have the
same observable behaviour as the sequences they replace, including error messages
and line numbers. Fusions, applied only when no jump lands inside the sequence:
`LOAD_LOCAL s; PUSH_INT k; ADD|SUB; STORE_LOCAL s` → `INC_LOCAL` (k in 0..=i32::MAX);
`PUSH_INT k; ADD|SUB|MUL` → imm op (`DIV`/`REM` only when k ≠ 0);
`LT|LE|GT|GE; JUMP_IF_FALSE t` → `JUMP_IF_NOT_*`. Before fusing, the optimizer folds constant integer arithmetic, integer
comparisons, `NEG` and `NOT` (never an operation that would fail at run time).
Because the step limit counts
executed instructions, optimized code uses fewer steps than unoptimized code.
The VM predecodes each function once into an instruction array. Versions 7 to 10
files are no longer readable (version 9 added `ASSERT_FAIL`, 10 `STR`, 11 `LIST`, 12 `MATH`, 13 `IO`, 14 `CALL_EXTERN` and the extern table, 15 `SPAWN`/`AWAIT`/`YIELD`, 16 `UNWRAP`, the `Result` enum and `IO` returning it, 17 `STR` ParseInt returning it, 18 `SHOW` and the globals, 19 the system functions of `IO`, 20 `IO_START`, 21 `JSON`, 22 `ATTEMPT`, and passwords in `IO`, 23 `sha256`, `remote_address` and the databases, 24 `http_receive` and `image_clean`, 25 `image_resize`, 26 the list and math functions of 0.21, 27 the text formatting, `tls_listen`, running programs, time zones and workers of 0.22, 29 `totp_code`).

Enums have a table like structs (name, and variants with payload sizes), placed
between the struct table and the function table. Payload values are read with
`TUPLE_GET k`. The verifier checks every `MAKE_VARIANT` against the table. `match`
has no instructions of its own: the checker lowers it to `IS_VARIANT`, `EQ` and
jumps.

The built-in `Result` and `Option` are ordinary enums that the compiler always
puts at indexes 0 (`Ok` is variant 0, `Err` is variant 1) and 1 (`Some` is
variant 0, `None` is variant 1); user enums follow.

A trait used as a type also has an enum, after the user's, named `dyn Name`: one
variant per implementing type, carrying the value (a trait nobody implements has
one variant without a value, never built). A method call through the trait is an
ordinary `CALL` to a generated function that picks the implementation with
`IS_VARIANT`, so traits add no instruction. `print` writes such a value as the
value inside; a space cannot occur in a user type name.

The verifier
rejects a module that uses a `Result`-returning `IO` or `STR` function unless
enum 0 has that shape, or `EnvVar` unless enum 1 has that of `Option`. `?` also has no instruction of its own: the result is kept in a
hidden local, and on `Err` the function pops whatever the unfinished expression
had on the stack and returns the result.

Structs are declared in a struct table (name and field names) stored between the
constant pool and the function table; the VM uses the names only for printing.
Fields are read with `TUPLE_GET k` (it accepts tuples and structs). Struct values
are reference-counted and copy-on-write like lists. The verifier checks that every
`MAKE_STRUCT` names an existing definition with a matching field count and that
every definition has 1–255 fields.

Lists are reference-counted and copy-on-write: copying a list value (`LOAD_LOCAL`,
`DUP`, argument passing) is O(1) and the first write to a shared list copies it,
so lists behave as values. `LIST_PUSH`/`LIST_SET` verify that the slot is in
range; the VM re-checks operand types and never trusts them.

## Globals

A top-level variable that functions use lives in a global slot, shared by all
frames and tasks. The verifier bounds the indices. A slot starts as unit; the
checker rejects programs that could read one early, and hand-written bytecode
that does gets a type mismatch, not undefined behaviour.

The in-place instructions (`LIST_PUSH`, `LIST_SET`, `FIELD_SET`, `MAP_SET`,
`SET_ADD`, `REMOVE`) only address locals. To apply one to a global, the compiler
emits `SWAP_GLOBAL g t`, the instruction on the scratch local `t`, then
`SWAP_GLOBAL g t` again, so the collection is never copied.

## Calls

`CALL f` pops `arity(f)` arguments, pushes a new frame whose locals `0..arity`
are those arguments (argument 0 in slot 0; the remaining locals start as unit)
and continues at the callee's first instruction. `RETURN` pops the result,
discards the frame and pushes the result onto the caller's operand stack. Each
frame has its own operand stack, so a callee cannot disturb its caller.

A closure is a function index and the values it holds. `CALL_VALUE n` calls that
function with the n arguments **followed by the closure itself**, so its arity
must be n + 1; the VM checks this at run time, since the verifier does not know
which closure will be there. The function reads the values with `TUPLE_GET`. A
named function used as a value is called through a small generated one.

Function 0 is the entry function: it ends with `HALT` and can never be a call
target. Every other function ends with `RETURN` (functions returning `Unit`
emit `PUSH_UNIT; RETURN`) or, when the type checker has proven all paths
return, with `TRAP` as a loud, verifiable terminator.

The VM keeps its frames on the heap and never recurses, so deep recursion
cannot overflow the host stack; it stops at `max_call_depth` instead.

Version history: format 1 (0.1 and 0.2) had no calls; version 2 adds `CALL`,
`RETURN`, `PUSH_UNIT` and `TRAP`; version 3 adds `PUSH_FLOAT`, the float
arithmetic/comparison ops and the two conversions. Older files are rejected.

Deviation from the master spec's initial list: `AND`/`OR` are compiled to
`DUP` + conditional jump so that `&&`/`||` short-circuit, and `CONCAT`/`NEG`
were added. `ALLOC`, `LOAD_FIELD`, `STORE_FIELD` and `PUSH_FLOAT` arrive with structs and
floats (0.4.0).

## Verification

Before execution: all instructions decode; constant and local indices are in
range; jump targets are instruction boundaries; `CALL` targets an existing function
other than 0; `RETURN` is reached with exactly one value on the stack; stack
depth (a call pops its arguments) never underflows, never exceeds 1024, and is identical on every path into a join point; control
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

Default: 1,000,000,000 instructions per run (shared across all frames); 10,000
nested calls; 16 MiB per string value; 10,000,000 elements per list.
