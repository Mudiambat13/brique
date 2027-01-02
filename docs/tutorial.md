# Learn BRIQUE step by step

This guide starts from nothing: you need to know nothing about programming. At the
end, you will have written a real application, the stock of a shop, that works in a
browser.

Each example is followed by what it prints. Copy them, change them, make mistakes:
that is how one learns. The examples of this page are run automatically each time
BRIQUE changes, so they work.

You need BRIQUE 0.13.0 or later: `brique --version` tells.

1. [The first program](#1-the-first-program)
2. [Names for values](#2-names-for-values)
3. [Text](#3-text)
4. [Deciding and repeating](#4-deciding-and-repeating)
5. [Functions](#5-functions)
6. [Lists and maps](#6-lists-and-maps)
7. [Structs](#7-structs)
8. [Enums and `match`](#8-enums-and-match)
9. [When something fails](#9-when-something-fails)
10. [Functions as values](#10-functions-as-values)
11. [The application: the stock of a shop](#11-the-application-the-stock-of-a-shop)
12. [A web page](#12-a-web-page)
13. [Giving the program to somebody](#13-giving-the-program-to-somebody)
14. [What next?](#14-what-next)

## 1. The first program

[Install BRIQUE](../README.md#getting-started), then make a file `hello.bq`:

```rust bq
// This is a comment: BRIQUE does not read it.
print("Hello!");
```

```text
Hello!
```

Run it in a terminal:

```sh
brique run hello.bq
```

`print` shows what it is given. Each instruction ends with `;`.

If you forget something, BRIQUE refuses to run the program and shows the place:

```text
error: expected `;` after expression, found end of file
 --> hello.bq:2:16
```

Look at the line that is shown first: the mistake is there, or just before.

> **To try something quickly**, type `brique repl`: each line runs at once.
> `:quit` leaves.

## 2. Names for values

```rust bq
let price = 500;
let quantity = 3;
print(price * quantity);
```

```text
1500
```

`let` gives a name to a value, which no longer changes. For a value that changes,
write `var`:

```rust bq
var stock = 10;
stock = stock - 3;
stock += 5;    // the same as: stock = stock + 5
print(stock);
```

```text
12
```

Each value has a **type**. BRIQUE finds it by itself, and you can write it:

```rust bq
let items: Int = 12;                  // a whole number
let rate: Float = 0.16;               // a number with a point
let name: String = "Soap";            // a text
let open: Bool = true;                // true or false
let people = 120_000_000;             // _ makes it easier to read
print(items / 5);                     // between whole numbers: the whole part
print(items % 5);                     // the remainder
print(to_float(items) * rate);
print(open && items > 100);
print(people);
```

```text
2
2
1.92
false
120000000
```

BRIQUE never mixes types silently: `items * rate` is refused, because one is an `Int`
and the other a `Float`. Convert with `to_float` or `to_int`.

**Your turn.** A bag of cement costs 24,500. How much do 18 bags cost, and how much
does each one cost on average if transport adds 30,000 in all?

<details><summary>An answer</summary>

```rust bq
let bag = 24_500;
let total = bag * 18;
print(total);
print((total + 30_000) / 18);
```

```text
441000
26166
```

</details>

## 3. Text

Between braces, a text holds values:

```rust bq
let name = "Soap";
let price = 500;
print("{name}: ${price}");
print("Three of them: ${price * 3}");
print(to_upper(name) + "!");
print(len(name));
```

```text
Soap: $500
Three of them: $1500
SOAP!
4
```

For several lines, use `"""`:

```rust bq
let client = "Ann";
let message = """
    Hello {client},
      your order is ready.
    """;
print(message);
```

```text
Hello Ann,
  your order is ready.
```

What you type arrives through `read_line()`; chapter 9 explains why there is an
`unwrap` around it.

```rust
print("Your name?");
let name = unwrap(read_line());
print("Hello {name}!");
```

## 4. Deciding and repeating

```rust bq
let stock = 4;
if stock == 0 {
    print("There is none left.");
} else if stock < 5 {
    print("Time to order some.");
} else {
    print("All is well.");
}
```

```text
Time to order some.
```

Compare with `==` (equal), `!=` (different), `<`, `<=`, `>` and `>=`. Combine with `&&`
(and), `||` (or) and `!` (not).

`for` repeats for each number; the last one is not included:

```rust bq
for i in 1..4 {
    print("{i} x 7 = {i * 7}");
}
```

```text
1 x 7 = 7
2 x 7 = 14
3 x 7 = 21
```

`while` repeats as long as a condition is true:

```rust bq
var savings = 1_000;
var months = 0;
while savings < 5_000 {
    savings += 750;
    months += 1;
}
print("{months} months to have {savings}");
```

```text
6 months to have 5500
```

In a loop, `break` stops everything and `continue` goes to the next turn. `loop`
repeats without end, until a `break`.

**Your turn.** Print the numbers from 1 to 15, but "Fizz" for the multiples of 3,
"Buzz" for those of 5, and "FizzBuzz" for those of both.

<details><summary>An answer</summary>

```rust bq
for n in 1..16 {
    if n % 15 == 0 {
        print("FizzBuzz");
    } else if n % 3 == 0 {
        print("Fizz");
    } else if n % 5 == 0 {
        print("Buzz");
    } else {
        print(n);
    }
}
```

```text
1
2
Fizz
4
Buzz
Fizz
7
8
Fizz
Buzz
11
Fizz
13
14
FizzBuzz
```

</details>

## 5. Functions

A function gives a name to a computation, to use it again:

```rust bq
fn total_price(price: Int, quantity: Int) -> Int {
    let total = price * quantity;
    if quantity >= 10 {
        return total - total / 10;    // 10 % off
    }
    return total;
}

print(total_price(500, 3));
print(total_price(500, 20));
```

```text
1500
9000
```

Between parentheses is what the function receives, with the types. After `->` is the
type of what it returns. A function that returns nothing has no `->`.

A function can return several values, and `let` separates them:

```rust bq
fn change(given: Int, price: Int) -> (Int, Int) {
    let rest = given - price;
    return (rest / 500, rest % 500);
}

let (notes, coins) = change(5_000, 3_200);
print("{notes} notes of 500, and {coins} in coins");
```

```text
3 notes of 500, and 300 in coins
```

**Your turn.** Write `is_prime(n: Int) -> Bool`, which tells whether a number can only
be divided by 1 and itself. Print the prime numbers up to 30.

<details><summary>An answer</summary>

```rust bq
fn is_prime(n: Int) -> Bool {
    if n < 2 {
        return false;
    }
    var d = 2;
    while d * d <= n {
        if n % d == 0 {
            return false;
        }
        d += 1;
    }
    return true;
}

for n in 0..31 {
    if is_prime(n) {
        print(n);
    }
}
```

```text
2
3
5
7
11
13
17
19
23
29
```

</details>

## 6. Lists and maps

A list keeps values of the same type, in order. The first one has number 0:

```rust bq
var prices = [500, 1_200, 800];
print(prices[0]);
push(prices, 300);        // adds at the end
prices[1] = 1_000;
print(prices);
print(len(prices));
print(sum(prices));

var highest = 0;
for p in prices {
    if p > highest {
        highest = p;
    }
}
print(highest);
```

```text
500
[500, 1000, 800, 300]
4
2600
1000
```

Asking for `prices[9]` stops the program with a clear error, rather than giving
anything at all.

A `Map` finds a value from a key:

```rust bq
var stock = {"soap": 10, "sugar": 4};
stock["rice"] = 25;
print(stock["soap"]);
print(contains(stock, "salt"));
for name in keys(stock) {
    print("{name}: {stock[name]}");
}
```

```text
10
false
rice: 25
soap: 10
sugar: 4
```

An empty list needs its type: `let names: List<String> = [];`.

**Your turn.** Take a sentence and count how many times each word appears.
`split(sentence, " ")` gives the list of its words.

<details><summary>An answer</summary>

```rust bq
let sentence = "the cat sees the dog and the dog sleeps";
var count: Map<String, Int> = {};
for word in split(sentence, " ") {
    if contains(count, word) {
        count[word] += 1;
    } else {
        count[word] = 1;
    }
}
print(count);
```

```text
{"and": 1, "cat": 1, "dog": 2, "sees": 1, "sleeps": 1, "the": 3}
```

</details>

## 7. Structs

A struct holds values that go together:

```rust bq
struct Item {
    name: String,
    quantity: Int,
    price: Int
}

impl Item {
    fn value(self) -> Int {
        return self.quantity * self.price;
    }
}

var soap = Item { name: "Soap", quantity: 10, price: 500 };
soap.quantity -= 3;
print(soap);
print("{soap.name}: ${soap.value()}");
```

```text
Item { name: "Soap", quantity: 7, price: 500 }
Soap: $3500
```

The functions in `impl` are called **methods**: they are used with a dot, and `self` is
the value before this dot.

Copying a struct or a list really makes another one. Changing the copy does not touch
the original:

```rust bq
let monday = [10, 4];
var tuesday = monday;
tuesday[0] = 7;
print(monday);
print(tuesday);
```

```text
[10, 4]
[7, 4]
```

## 8. Enums and `match`

An enum says that a value is one thing **or** another, each with its own information:

```rust bq
enum Payment {
    Cash,
    Mobile(String),
    Credit(String, Int)
}

fn describe(p: Payment) -> String {
    match p {
        Payment::Cash => { return "in cash"; }
        Payment::Mobile(number) => { return "by phone, from {number}"; }
        Payment::Credit(client, days) => { return "{client} will pay in {days} days"; }
    }
}

print(describe(Payment::Cash));
print(describe(Payment::Mobile("0990000000")));
print(describe(Payment::Credit("Ann", 30)));
```

```text
in cash
by phone, from 0990000000
Ann will pay in 30 days
```

`match` chooses the branch that fits, and names what the value holds. If you add
`Payment::Cheque` one day, BRIQUE will show you each `match` to complete: nothing is
forgotten.

## 9. When something fails

Reading a number in a text can fail. BRIQUE neither stops nor guesses: it gives a
`Result`, either `Ok` with the value or `Err` with the reason.

```rust bq
for text in ["12", "twelve"] {
    match parse_int(text) {
        Ok(n) => { print("twice that: {n * 2}"); }
        Err(why) => { print("impossible: {why}"); }
    }
}
```

```text
twice that: 24
impossible: cannot parse "twelve" as Int
```

Your functions can do the same. The sign `?` means: "if this is an error, return it at
once; if not, go on with the value".

```rust bq
fn total(price: String, quantity: String) -> Result<Int, String> {
    let p = parse_int(price)?;
    let q = parse_int(quantity)?;
    if q <= 0 {
        return Err("the quantity must be positive");
    }
    return Ok(p * q);
}

print(total("500", "3"));
print(total("500", "three"));
print(total("500", "0"));
```

```text
Ok(1500)
Err("cannot parse \"three\" as Int")
Err("the quantity must be positive")
```

A value that may just be missing is an `Option`: `Some(value)` or `None`.

```rust bq
fn search(names: List<String>, wanted: String) -> Option<Int> {
    for i in 0..len(names) {
        if names[i] == wanted {
            return Some(i);
        }
    }
    return None;
}

print(search(["soap", "rice"], "rice"));
print(search(["soap", "rice"], "salt"));
print(unwrap_or(search(["soap", "rice"], "salt"), -1));
```

```text
Some(1)
None
-1
```

`unwrap(x)` takes the value, and stops the program if there is none. It is handy to
try things; in a real application, prefer `match` or `?`.

## 10. Functions as values

`|a| a * 2` is a small function without a name. It is given to other functions, which
apply it to a whole list:

```rust bq
let prices = [500, 1_200, 800, 3_000];
print(map(prices, |p| p + 100));              // changes each value
print(filter(prices, |p| p < 1_000));         // keeps those that fit
print(fold(prices, 0, |total, p| total + p)); // makes one value of them
print(any(prices, |p| p > 2_000));            // is there one?
```

```text
[600, 1300, 900, 3100]
[500, 800]
5500
true
```

## 11. The application: the stock of a shop

You know all that is needed. Make a **project**: a folder with your code.

```sh
stone new shop
cd shop
brique run
```

The program is in `src/main.bq`. We will cut it into three files, or **modules**:

| File | Role |
|---|---|
| `src/stock.bq` | the rules of the stock, without screen or file |
| `src/page.bq` | the web page |
| `src/main.bq` | what the user asks for |

The finished project is in [`examples/shop`](../examples/shop). Here are its main
parts.

### The rules

`src/stock.bq`:

```rust
pub struct Item { name: String, quantity: Int, price: Int }
```

`pub` lets the other files use it. Selling first checks that it is possible:

`src/stock.bq`:

```rust
/// Takes out what is sold, if there is enough.
pub fn sell(stock: List<Item>, name: String, quantity: Int) -> Result<List<Item>, String> {
    if quantity <= 0 {
        return Err("the quantity must be positive");
    }
    match place(stock, name) {
        None => { return Err("unknown item: {name}"); }
        Some(i) => {
            if stock[i].quantity < quantity {
                return Err("only {stock[i].quantity} {name} left");
            }
            var changed = stock;
            changed[i].quantity -= quantity;
            return Ok(changed);
        }
    }
}
```

The function does not change the stock it receives: it returns the new one. If the sale
is impossible, nothing has changed. `place` is a function of the same file that looks
for the item, like `search` in chapter 9.

### Keeping the stock in a file

An item becomes a line, `Soap;10;500`:

`src/stock.bq`:

```rust
/// One line for each item: `name;quantity;price`.
pub fn to_text(stock: List<Item>) -> String {
    return join(map(stock, |item| "{item.name};{item.quantity};{item.price}\n"), "");
}
```

And the main program reads and writes the file:

`src/main.bq`:

```rust
fn load() -> Result<List<stock::Item>, String> {
    if !file_exists(FILE) {
        return Ok([]);
    }
    return stock::from_text(read_file(FILE)?);
}

fn save(items: List<stock::Item>) -> Result<Unit, String> {
    return write_file(FILE, stock::to_text(items));
}
```

`import stock;` at the top of the file gives access to the module, and `stock::` goes
before what is taken from it.

### Listening to the user

`args()` gives the words written after the name of the program:

`src/main.bq`:

```rust
fn run(words: List<String>) -> Result<Unit, String> {
    if len(words) == 1 && words[0] == "list" {
        return show();
    }
```

Reading and writing files needs your consent, with `--allow-fs`. So a program found on
the Internet cannot touch your files without you knowing. After `--` come the words for
the program:

```sh
brique run --allow-fs -- add Soap 10 500
brique run --allow-fs -- add "Sugar 1 kg" 4 3000
brique run --allow-fs -- sell Soap 3
brique run --allow-fs -- list
```

```text
Soap: 7 at $500
Sugar 1 kg: 4 at $3000
Value of the stock: $15500
```

### Checking the rules

A test is a function whose name starts with `test_`, in the folder `tests`. It imports
the project by its name:

`tests/stock.bq`:

```rust
import shop::stock;
```

`tests/stock.bq`:

```rust
fn test_sell() -> Result<Unit, String> {
    let s = example()?;
    assert(stock::sell(s, "Soap", 3)?[0].quantity == 7);
    assert(is_err(stock::sell(s, "Soap", 11)));
    assert(is_err(stock::sell(s, "Soap", -1)));
    assert(is_err(stock::sell(s, "Rice", 1)));
    return Ok();
}
```

```sh
brique test
```

```text
ok    tests/stock.bq::test_add
ok    tests/stock.bq::test_sell
ok    tests/stock.bq::test_text

3 passed, 0 failed
```

Run the tests after each change: you will know at once if something no longer works.

## 12. A web page

A site is a program that waits for requests and answers them. `tcp_listen` waits,
`http_read` reads a request and `http_reply` answers:

`src/main.bq`:

```rust
fn site(port: Int) -> Result<Unit, String> {
    let server = tcp_listen("127.0.0.1", port)?;
    print("Open http://127.0.0.1:{local_port(server)}");
    loop {
        // the next visitor does not wait for this one
        welcome(await tcp_accept(server)?);
    }
}
```

A visitor may be slow, and the others must not wait for them: this is what `async` and
`await` are for.

* An `async` function is a **task**: calling it only sets it going. The loop goes on
  to the next visitor at once.
* `await` means: "wait for this, and let the other tasks work meanwhile".

`src/main.bq`:

```rust
async fn welcome(visitor: Connection) {
    match await answer(visitor) {
        Ok(_) => {}
        Err(why) => {
            print(why);
            close(visitor);
        }
    }
}
```

The browser asks for a page with `GET`, and sends a form with `POST`:

`src/main.bq`:

```rust
async fn answer(visitor: Connection) -> Result<Unit, String> {
    let (method, path, _query, _headers, body) = await http_read(visitor)?;
    var message = "";
    if method == "POST" {
        match action(path, body) {
            // the browser goes back to the page, which shows the new stock
            Ok(_) => { return await http_reply(visitor, 303, { "Location": "/" }, ""); }
            Err(why) => { message = why; }
        }
    } else if path != "/" {
        return await http_reply(visitor, 404, {}, "There is no such page.");
    }
    let html = page::home(load()?, message);
    return await http_reply(visitor, 200, { "Content-Type": "text/html; charset=utf-8" }, html);
}
```

The page is a text, written in HTML, with the values of the stock between braces. The
braces of the style are doubled, because they do not hold a value:

`src/page.bq`:

```rust
pub fn home(items: List<stock::Item>, message: String) -> String {
    let rows = join(map(items, |item| row(item)), "\n");
    return """
    <!doctype html>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width">
    <title>My shop</title>
    <style>
      body {{ font-family: sans-serif; margin: 2em }}
      td {{ padding: 0.3em 1em }}
    </style>
    <h1>My shop</h1>
    <p><strong>{safe(message)}</strong></p>
    <table>{rows}</table>
    <p>Value of the stock: ${stock::value(items)}</p>
    <form method="post" action="/add">
      <input name="name" placeholder="Item" required>
      <input type="number" name="quantity" placeholder="Quantity" min="1" required>
      <input type="number" name="price" placeholder="Price" min="0" required>
      <button>Add</button>
    </form>
    """;
}
```

> **Important.** The name of an item is written by somebody. If it contains
> `<script>`, it must not become code in the page: that is what the function `safe` is
> for, which replaces `<` with `&lt;`. Do it for everything that comes from a user.

Run the site, then open the address that it prints:

```sh
brique run --allow-fs --allow-net -- site
```

`127.0.0.1` means "only this computer": nobody else sees the page. The program has
neither password nor encryption. It is fit for learning and for local use, not for the
Internet.

## 13. Giving the program to somebody

```sh
brique build --release --allow-fs --allow-net
```

The program is in `build/shop` (`build\shop.exe` on Windows). It works on a computer with
the same system, without installing BRIQUE. The permissions given here are final for
this file.

## 14. What next?

**Improve the shop.** From the easiest to the hardest:

1. Show "to order" next to the items of which fewer than 5 are left.
2. Add the command `remove NAME`, with its test.
3. Write each sale in `sales.txt`, with the date: see `append_file`, `now` and
   `format_date`.
4. Make a page that shows the sales of the day.

**To go further:**

- [The language reference](specification/language.md): all that BRIQUE accepts, with
  traits, generic types and tasks.
- [Stone](stone.md): using and sharing packages.
- [The VS Code extension](../editors/vscode/README.md): seeing mistakes as you write.
- [`examples/`](../examples): other complete programs, such as `weather.bq`, which
  asks an online service for the weather.

Is a sentence of this guide not clear? Open an issue on
[GitHub](https://github.com/Mudiambat13/brique/issues): it is the guide that needs
correcting.
