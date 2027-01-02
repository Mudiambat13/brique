# Apprendre BRIQUE pas à pas

Ce guide part de zéro : aucune connaissance de la programmation n'est demandée.
À la fin, vous aurez écrit une vraie application, la gestion du stock d'une
boutique, utilisable dans un navigateur.

Chaque exemple est suivi de ce qu'il affiche. Recopiez-les, changez-les, trompez-vous :
c'est ainsi qu'on apprend. Les exemples de cette page sont exécutés
automatiquement à chaque changement de BRIQUE, donc ils marchent.

Il faut BRIQUE 0.13.0 ou plus récent : `brique --version` le dit.

1. [Le premier programme](#1-le-premier-programme)
2. [Donner un nom aux valeurs](#2-donner-un-nom-aux-valeurs)
3. [Les textes](#3-les-textes)
4. [Décider et répéter](#4-décider-et-répéter)
5. [Les fonctions](#5-les-fonctions)
6. [Les listes et les dictionnaires](#6-les-listes-et-les-dictionnaires)
7. [Les structures](#7-les-structures)
8. [Les enums et `match`](#8-les-enums-et-match)
9. [Quand quelque chose échoue](#9-quand-quelque-chose-échoue)
10. [Des fonctions comme valeurs](#10-des-fonctions-comme-valeurs)
11. [L'application : le stock d'une boutique](#11-lapplication--le-stock-dune-boutique)
12. [Une page web](#12-une-page-web)
13. [Donner le programme à quelqu'un](#13-donner-le-programme-à-quelquun)
14. [Et ensuite ?](#14-et-ensuite-)

## 1. Le premier programme

[Installez BRIQUE](installation.md), puis créez un fichier `bonjour.bq` :

```rust bq
// Ceci est un commentaire : BRIQUE ne le lit pas.
print("Bonjour !");
```

```text
Bonjour !
```

Lancez-le dans un terminal :

```sh
brique run bonjour.bq
```

`print` affiche ce qu'on lui donne. Chaque instruction se termine par `;`.

Si vous oubliez quelque chose, BRIQUE refuse de lancer le programme et montre
l'endroit :

```text
error: expected `;` after expression, found end of file
 --> bonjour.bq:2:19
```

Les messages sont en anglais. Lisez d'abord la ligne montrée : l'erreur est là, ou
juste avant.

> **Pour essayer vite**, tapez `brique repl` : chaque ligne s'exécute aussitôt.
> `:quit` pour sortir.

## 2. Donner un nom aux valeurs

```rust bq
let prix = 500;
let quantite = 3;
print(prix * quantite);
```

```text
1500
```

`let` donne un nom à une valeur, qui ne change plus. Pour une valeur qui change,
écrivez `var` :

```rust bq
var stock = 10;
stock = stock - 3;
stock += 5;    // la même chose que : stock = stock + 5
print(stock);
```

```text
12
```

Chaque valeur a un **type**. BRIQUE le trouve tout seul, et vous pouvez l'écrire :

```rust bq
let articles: Int = 12;               // nombre entier
let taux: Float = 0.16;               // nombre à virgule (avec un point)
let nom: String = "Savon";            // texte
let ouvert: Bool = true;              // vrai (true) ou faux (false)
let population = 120_000_000;         // des _ pour mieux lire
print(articles / 5);                  // entre entiers : la partie entière
print(articles % 5);                  // le reste
print(to_float(articles) * taux);
print(ouvert && articles > 100);
print(population);
```

```text
2
2
1.92
false
120000000
```

BRIQUE ne mélange pas les types en silence : `articles * taux` est refusé, car l'un
est un `Int` et l'autre un `Float`. On convertit avec `to_float` ou `to_int`.

**À vous.** Un sac de ciment coûte 24 500 FC. Combien coûtent 18 sacs, et combien
coûte en moyenne chaque sac si le transport ajoute 30 000 FC en tout ?

<details><summary>Une réponse</summary>

```rust bq
let sac = 24_500;
let total = sac * 18;
print(total);
print((total + 30_000) / 18);
```

```text
441000
26166
```

</details>

## 3. Les textes

Entre accolades, un texte contient des valeurs :

```rust bq
let nom = "Savon";
let prix = 500;
print("{nom} : {prix} FC");
print("Trois {nom}s : {prix * 3} FC");
print(to_upper(nom) + " !");
print(len(nom));
```

```text
Savon : 500 FC
Trois Savons : 1500 FC
SAVON !
5
```

Sur plusieurs lignes, utilisez `"""` :

```rust bq
let client = "Anne";
let message = """
    Bonjour {client},
      votre commande est prête.
    """;
print(message);
```

```text
Bonjour Anne,
  votre commande est prête.
```

Ce que vous tapez arrive par `read_line()` ; nous verrons au chapitre 9 pourquoi il
faut `unwrap` autour.

```rust
print("Votre nom ?");
let nom = unwrap(read_line());
print("Bonjour {nom} !");
```

## 4. Décider et répéter

```rust bq
let stock = 4;
if stock == 0 {
    print("Il n'y en a plus.");
} else if stock < 5 {
    print("Il faut en commander.");
} else {
    print("Tout va bien.");
}
```

```text
Il faut en commander.
```

On compare avec `==` (égal), `!=` (différent), `<`, `<=`, `>` et `>=`. On combine avec
`&&` (et), `||` (ou) et `!` (non).

`for` répète pour chaque nombre ; le dernier n'est pas compris :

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

`while` répète tant qu'une condition est vraie :

```rust bq
var epargne = 1_000;
var mois = 0;
while epargne < 5_000 {
    epargne += 750;
    mois += 1;
}
print("{mois} mois pour avoir {epargne} FC");
```

```text
6 mois pour avoir 5500 FC
```

Dans une boucle, `break` arrête tout et `continue` passe au tour suivant. `loop`
répète sans fin, jusqu'à un `break`.

**À vous.** Affichez les nombres de 1 à 15, mais « Fizz » pour les multiples de 3,
« Buzz » pour ceux de 5, et « FizzBuzz » pour ceux des deux.

<details><summary>Une réponse</summary>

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

## 5. Les fonctions

Une fonction donne un nom à un calcul, pour s'en resservir :

```rust bq
fn prix_total(prix: Int, quantite: Int) -> Int {
    let total = prix * quantite;
    if quantite >= 10 {
        return total - total / 10;    // 10 % de remise
    }
    return total;
}

print(prix_total(500, 3));
print(prix_total(500, 20));
```

```text
1500
9000
```

Entre parenthèses, ce que la fonction reçoit, avec les types. Après `->`, le type de
ce qu'elle renvoie. Une fonction qui ne renvoie rien n'a pas de `->`.

Une fonction peut renvoyer plusieurs valeurs, et `let` les sépare :

```rust bq
fn monnaie(donne: Int, prix: Int) -> (Int, Int) {
    let reste = donne - prix;
    return (reste / 500, reste % 500);
}

let (billets, pieces) = monnaie(5_000, 3_200);
print("{billets} billets de 500 et {pieces} FC");
```

```text
3 billets de 500 et 300 FC
```

**À vous.** Écrivez `est_premier(n: Int) -> Bool`, qui dit si un nombre n'est divisible
que par 1 et lui-même. Affichez les nombres premiers jusqu'à 30.

<details><summary>Une réponse</summary>

```rust bq
fn est_premier(n: Int) -> Bool {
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
    if est_premier(n) {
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

## 6. Les listes et les dictionnaires

Une liste garde des valeurs du même type, dans l'ordre. La première a le numéro 0 :

```rust bq
var prix = [500, 1_200, 800];
print(prix[0]);
push(prix, 300);          // ajoute à la fin
prix[1] = 1_000;
print(prix);
print(len(prix));
print(sum(prix));

var plus_cher = 0;
for p in prix {
    if p > plus_cher {
        plus_cher = p;
    }
}
print(plus_cher);
```

```text
500
[500, 1000, 800, 300]
4
2600
1000
```

Demander `prix[9]` arrête le programme avec une erreur claire, plutôt que de donner
n'importe quoi.

Un dictionnaire (`Map`) retrouve une valeur à partir d'une clé :

```rust bq
var stock = {"savon": 10, "sucre": 4};
stock["riz"] = 25;
print(stock["savon"]);
print(contains(stock, "sel"));
for nom in keys(stock) {
    print("{nom} : {stock[nom]}");
}
```

```text
10
false
riz : 25
savon : 10
sucre : 4
```

Une liste vide a besoin de son type : `let noms: List<String> = [];`.

**À vous.** À partir d'une phrase, comptez combien de fois chaque mot apparaît.
`split(phrase, " ")` donne la liste des mots.

<details><summary>Une réponse</summary>

```rust bq
let phrase = "le chat voit le chien et le chien dort";
var compte: Map<String, Int> = {};
for mot in split(phrase, " ") {
    if contains(compte, mot) {
        compte[mot] += 1;
    } else {
        compte[mot] = 1;
    }
}
print(compte);
```

```text
{"chat": 1, "chien": 2, "dort": 1, "et": 1, "le": 3, "voit": 1}
```

</details>

## 7. Les structures

Une structure réunit des valeurs qui vont ensemble :

```rust bq
struct Article {
    nom: String,
    quantite: Int,
    prix: Int
}

impl Article {
    fn valeur(self) -> Int {
        return self.quantite * self.prix;
    }
}

var savon = Article { nom: "Savon", quantite: 10, prix: 500 };
savon.quantite -= 3;
print(savon);
print("{savon.nom} : {savon.valeur()} FC");
```

```text
Article { nom: "Savon", quantite: 7, prix: 500 }
Savon : 3500 FC
```

Les fonctions dans `impl` s'appellent des **méthodes** : elles s'utilisent avec un
point, et `self` est la valeur devant ce point.

Copier une structure ou une liste en fait vraiment une autre. Changer la copie ne
touche pas l'originale :

```rust bq
let lundi = [10, 4];
var mardi = lundi;
mardi[0] = 7;
print(lundi);
print(mardi);
```

```text
[10, 4]
[7, 4]
```

## 8. Les enums et `match`

Une enum dit qu'une valeur est une chose **ou** une autre, chacune avec ses
informations :

```rust bq
enum Paiement {
    Especes,
    Mobile(String),
    Credit(String, Int)
}

fn decrire(p: Paiement) -> String {
    match p {
        Paiement::Especes => { return "en espèces"; }
        Paiement::Mobile(numero) => { return "par téléphone, depuis {numero}"; }
        Paiement::Credit(client, jours) => { return "{client} paiera dans {jours} jours"; }
    }
}

print(decrire(Paiement::Especes));
print(decrire(Paiement::Mobile("0990000000")));
print(decrire(Paiement::Credit("Anne", 30)));
```

```text
en espèces
par téléphone, depuis 0990000000
Anne paiera dans 30 jours
```

`match` choisit la branche qui correspond, et donne des noms à ce que la valeur
contient. Si vous ajoutez un jour `Paiement::Cheque`, BRIQUE vous montrera chaque
`match` à compléter : rien n'est oublié.

## 9. Quand quelque chose échoue

Lire un nombre dans un texte peut échouer. BRIQUE ne s'arrête pas et ne devine pas :
il donne un `Result`, soit `Ok` avec la valeur, soit `Err` avec la raison.

```rust bq
for texte in ["12", "douze"] {
    match parse_int(texte) {
        Ok(n) => { print("le double : {n * 2}"); }
        Err(raison) => { print("impossible : {raison}"); }
    }
}
```

```text
le double : 24
impossible : cannot parse "douze" as Int
```

Vos fonctions peuvent faire pareil. Le signe `?` veut dire : « si c'est une erreur,
renvoie-la tout de suite ; sinon, continue avec la valeur ».

```rust bq
fn total(prix: String, quantite: String) -> Result<Int, String> {
    let p = parse_int(prix)?;
    let q = parse_int(quantite)?;
    if q <= 0 {
        return Err("la quantité doit être positive");
    }
    return Ok(p * q);
}

print(total("500", "3"));
print(total("500", "trois"));
print(total("500", "0"));
```

```text
Ok(1500)
Err("cannot parse \"trois\" as Int")
Err("la quantité doit être positive")
```

Une valeur qui peut simplement manquer est un `Option` : `Some(valeur)` ou `None`.

```rust bq
fn chercher(noms: List<String>, voulu: String) -> Option<Int> {
    for i in 0..len(noms) {
        if noms[i] == voulu {
            return Some(i);
        }
    }
    return None;
}

print(chercher(["savon", "riz"], "riz"));
print(chercher(["savon", "riz"], "sel"));
print(unwrap_or(chercher(["savon", "riz"], "sel"), -1));
```

```text
Some(1)
None
-1
```

`unwrap(x)` prend la valeur, et arrête le programme s'il n'y en a pas. C'est pratique
pour essayer ; dans une vraie application, préférez `match` ou `?`.

## 10. Des fonctions comme valeurs

`|a| a * 2` est une petite fonction sans nom. On la donne à d'autres fonctions, qui
l'appliquent à toute une liste :

```rust bq
let prix = [500, 1_200, 800, 3_000];
print(map(prix, |p| p + 100));            // change chaque valeur
print(filter(prix, |p| p < 1_000));       // garde celles qui conviennent
print(fold(prix, 0, |total, p| total + p));    // les réunit en une seule
print(any(prix, |p| p > 2_000));          // y en a-t-il une ?
```

```text
[600, 1300, 900, 3100]
[500, 800]
5500
true
```

## 11. L'application : le stock d'une boutique

Vous savez tout ce qu'il faut. Créez un **projet** : un dossier avec votre code.

```sh
stone new boutique
cd boutique
brique run
```

Le programme est dans `src/main.bq`. Nous allons le découper en trois fichiers, ou
**modules** :

| Fichier | Rôle |
|---|---|
| `src/stock.bq` | les règles du stock, sans écran ni fichier |
| `src/page.bq` | la page web |
| `src/main.bq` | ce que l'utilisateur demande |

Le projet terminé est dans [`examples/boutique`](../../examples/boutique). Voici ses
parties importantes.

### Les règles

`src/stock.bq` :

```rust
pub struct Article { nom: String, quantite: Int, prix: Int }
```

`pub` permet aux autres fichiers de s'en servir. Vendre vérifie d'abord que c'est
possible :

`src/stock.bq` :

```rust
/// Retire ce qui est vendu, s'il y en a assez.
pub fn vendre(stock: List<Article>, nom: String, quantite: Int) -> Result<List<Article>, String> {
    if quantite <= 0 {
        return Err("la quantité doit être positive");
    }
    match place(stock, nom) {
        None => { return Err("article inconnu : {nom}"); }
        Some(i) => {
            if stock[i].quantite < quantite {
                return Err("il ne reste que {stock[i].quantite} {nom}");
            }
            var nouveau = stock;
            nouveau[i].quantite -= quantite;
            return Ok(nouveau);
        }
    }
}
```

La fonction ne change pas le stock reçu : elle renvoie le nouveau. Si la vente est
impossible, rien n'a changé. `place` est une fonction du même fichier qui cherche
l'article, comme `chercher` au chapitre 9.

### Garder le stock dans un fichier

Un article devient une ligne, `Savon;10;500` :

`src/stock.bq` :

```rust
/// Une ligne par article : `nom;quantité;prix`.
pub fn en_texte(stock: List<Article>) -> String {
    return join(map(stock, |a| "{a.nom};{a.quantite};{a.prix}\n"), "");
}
```

Et le programme principal lit et écrit le fichier :

`src/main.bq` :

```rust
fn charger() -> Result<List<stock::Article>, String> {
    if !file_exists(FICHIER) {
        return Ok([]);
    }
    return stock::depuis_texte(read_file(FICHIER)?);
}

fn enregistrer(articles: List<stock::Article>) -> Result<Unit, String> {
    return write_file(FICHIER, stock::en_texte(articles));
}
```

`import stock;` au début du fichier donne accès au module, et `stock::` précède ce
qu'on y prend.

### Écouter l'utilisateur

`args()` donne les mots écrits après le nom du programme :

`src/main.bq` :

```rust
fn executer(mots: List<String>) -> Result<Unit, String> {
    if len(mots) == 1 && mots[0] == "liste" {
        return lister();
    }
```

Lire et écrire des fichiers demande votre accord, avec `--allow-fs`. Un programme
trouvé sur Internet ne peut donc pas toucher à vos fichiers sans que vous le
sachiez. Après `--` viennent les mots pour le programme :

```sh
brique run --allow-fs -- ajouter Savon 10 500
brique run --allow-fs -- ajouter "Sucre 1 kg" 4 3000
brique run --allow-fs -- vendre Savon 3
brique run --allow-fs -- liste
```

```text
Savon : 7 à 500 FC
Sucre 1 kg : 4 à 3000 FC
Valeur du stock : 15500 FC
```

### Vérifier les règles

Un test est une fonction dont le nom commence par `test_`, dans le dossier `tests`. Il
importe le projet par son nom :

`tests/stock.bq` :

```rust
import boutique::stock;
```

`tests/stock.bq` :

```rust
fn test_vendre() -> Result<Unit, String> {
    let s = exemple()?;
    assert(stock::vendre(s, "Savon", 3)?[0].quantite == 7);
    assert(is_err(stock::vendre(s, "Savon", 11)));
    assert(is_err(stock::vendre(s, "Savon", -1)));
    assert(is_err(stock::vendre(s, "Riz", 1)));
    return Ok();
}
```

```sh
brique test
```

```text
ok    tests/stock.bq::test_ajouter
ok    tests/stock.bq::test_vendre
ok    tests/stock.bq::test_texte

3 passed, 0 failed
```

Lancez les tests après chaque changement : vous saurez tout de suite si quelque chose
ne marche plus.

## 12. Une page web

Un site est un programme qui attend des demandes et y répond. `tcp_listen` attend,
`http_read` lit une demande et `http_reply` répond :

`src/main.bq` :

```rust
fn site(port: Int) -> Result<Unit, String> {
    let serveur = tcp_listen("127.0.0.1", port)?;
    print("Ouvrez http://127.0.0.1:{local_port(serveur)}");
    loop {
        // le visiteur suivant n'attend pas celui-ci
        accueillir(await tcp_accept(serveur)?);
    }
}
```

Un visiteur peut être lent. Il ne faut pas que les autres l'attendent : c'est le rôle
d'`async` et d'`await`.

* Une fonction `async` est une **tâche** : l'appeler ne fait que la mettre en route.
  La boucle passe aussitôt au visiteur suivant.
* `await` veut dire : « attends ceci, et laisse travailler les autres tâches
  pendant ce temps ».

`src/main.bq` :

```rust
async fn accueillir(visiteur: Connection) {
    match await repondre(visiteur) {
        Ok(_) => {}
        Err(raison) => {
            print(raison);
            close(visiteur);
        }
    }
}
```

Le navigateur demande une page avec `GET`, et envoie un formulaire avec `POST` :

`src/main.bq` :

```rust
async fn repondre(visiteur: Connection) -> Result<Unit, String> {
    let (methode, chemin, _parametres, _en_tetes, corps) = await http_read(visiteur)?;
    var message = "";
    if methode == "POST" {
        match action(chemin, corps) {
            // le navigateur revient à la page, qui montre le nouveau stock
            Ok(_) => { return await http_reply(visiteur, 303, { "Location": "/" }, ""); }
            Err(raison) => { message = raison; }
        }
    } else if chemin != "/" {
        return await http_reply(visiteur, 404, {}, "Cette page n'existe pas.");
    }
    let html = page::accueil(charger()?, message);
    return await http_reply(visiteur, 200, { "Content-Type": "text/html; charset=utf-8" }, html);
}
```

La page est un texte, écrit en HTML, avec les valeurs du stock entre accolades. Les
accolades du style sont doublées, car elles ne contiennent pas une valeur :

`src/page.bq` :

```rust
pub fn accueil(articles: List<stock::Article>, message: String) -> String {
    let lignes = join(map(articles, |a| ligne(a)), "\n");
    return """
    <!doctype html>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width">
    <title>Ma boutique</title>
    <style>
      body {{ font-family: sans-serif; margin: 2em }}
      td {{ padding: 0.3em 1em }}
    </style>
    <h1>Ma boutique</h1>
    <p><strong>{propre(message)}</strong></p>
    <table>{lignes}</table>
    <p>Valeur du stock : {stock::valeur(articles)} FC</p>
    <form method="post" action="/ajouter">
      <input name="nom" placeholder="Article" required>
      <input type="number" name="quantite" placeholder="Quantité" min="1" required>
      <input type="number" name="prix" placeholder="Prix" min="0" required>
      <button>Ajouter</button>
    </form>
    """;
}
```

> **Important.** Un nom d'article est écrit par quelqu'un. S'il contient
> `<script>`, il ne doit pas devenir du code dans la page : c'est le rôle de la
> fonction `propre`, qui remplace `<` par `&lt;`. Faites-le pour tout ce qui vient
> d'un utilisateur.

Lancez le site, puis ouvrez l'adresse affichée :

```sh
brique run --allow-fs --allow-net -- site
```

`127.0.0.1` veut dire « cet ordinateur seulement » : personne d'autre ne voit la page.
Le programme n'a ni mot de passe ni chiffrement.
Il convient pour apprendre et pour un usage local, pas pour Internet.

## 13. Donner le programme à quelqu'un

```sh
brique build --release --allow-fs --allow-net
```

Le programme est dans `build/boutique` (`build\boutique.exe` sous Windows). Il marche
sur un ordinateur du même système, sans installer BRIQUE. Les permissions données ici
sont définitives pour ce fichier.

## 14. Et ensuite ?

**Améliorez la boutique.** Par ordre de difficulté :

1. Affichez « à commander » à côté des articles dont il reste moins de 5.
2. Ajoutez la commande `supprimer NOM`, avec son test.
3. Notez chaque vente dans `ventes.txt`, avec la date : voyez `append_file`, `now` et
   `format_date`.
4. Faites une page qui montre les ventes du jour.

**Pour aller plus loin :**

- [La référence du langage](langage.md) : tout ce que BRIQUE accepte, dont les traits,
  les types génériques et les tâches.
- [Stone](stone.md) : utiliser et partager des paquets.
- [L'extension VS Code](vscode.md) : voir les erreurs pendant que vous écrivez.
- [`examples/`](../../examples) : d'autres programmes complets, dont `weather.bq`, qui
  demande la météo à un service en ligne.

Une phrase de ce guide n'est pas claire ? Ouvrez un ticket sur
[GitHub](https://github.com/Mudiambat13/brique/issues) : c'est le guide qu'il faut
corriger.
