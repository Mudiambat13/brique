# Référence du langage BRIQUE

[Documentation en français](README.md) · [English](../specification/language.md)

Ce document dit exactement ce qu'accepte la version de développement actuelle.
Ce qui était prévu et n'est pas écrit ici n'existe pas encore.

**Sommaire** : [types](#les-types) · [listes](#listes-et-tuples) ·
[`Result`](#result) · [`Option`](#option) · [tâches](#les-tâches-async-await) ·
[modules](#les-modules) · [structures](#les-structures) ·
[traits](#les-traits) · [génériques](#les-fonctions-génériques) ·
[enums](#enums-et-match) · [nombres](#les-nombres-à-virgule) ·
[variables](#déclarations-et-portée) · [fonctions](#les-fonctions) ·
[fermetures](#les-fermetures) · [instructions](#les-instructions) ·
[textes](#les-textes) · [limites](#les-limites)

## Le texte source

En UTF-8. Une marque d'ordre des octets au début est ignorée. Les lignes
finissent par `\n` ou `\r\n`. Commentaires : `// ...` jusqu'à la fin de la ligne,
`/* ... */` (sans imbrication).

## Les types

| Type | Valeurs |
|---|---|
| `Int` | entiers signés de 64 bits |
| `Float` (ou `Float64`) | nombres IEEE 754 binary64 |
| `Bool` | `true`, `false` |
| `String` | texte UTF-8, non modifiable |
| `Unit` | aucune valeur (le type des instructions ; ne peut être ni rangé ni affiché) |
| `UInt`, `Int8` à `Int32`, `UInt8` à `UInt32`, `Float32` | voir [Les autres types de nombres](#les-autres-types-de-nombres) |
| `Char` | un caractère ; voir [Les caractères](#les-caractères) |
| `List<T>` | suite de `T` qui peut grandir (`T` : tout type sauf `Unit`) |
| `(T1, T2, ...)` | tuple de 2 à 255 membres, de tout type sauf `Unit` |
| `Map<K, V>` | dictionnaire ordonné, de clés `K` vers des valeurs `V` (`V` : tout type sauf `Unit`) |
| `Set<T>` | ensemble ordonné d'éléments `T` |
| `Result<T, E>` | `Ok(T)` ou `Err(E)` ; voir [`Result`](#result) |
| `Option<T>` | `Some(T)` ou `None` ; voir [`Option`](#option) |
| `Nom` | une structure déclarée par `struct Nom { ... }`, ou une énumération déclarée par `enum Nom { ... }` |
| `fn(A, B) -> R` | une fonction qu'on peut ranger et transmettre ; voir [Les fermetures](#les-fermetures) |
| nom d'un trait | une valeur de n'importe quel type qui réalise ce trait ; voir [Les traits](#les-traits) |

Il n'y a **aucune conversion implicite**, avec une exception décrite dans
[Les traits](#les-traits) : une valeur est acceptée là où l'on attend un trait
qu'elle réalise. `Int` et `String` ne se mélangent jamais : `1 + "a"` est une
erreur de compilation.

### Listes et tuples

```
let xs = [1, 2, 3];              // List<Int>
let vide: List<String> = [];     // une liste vide a besoin d'un type
let t = (1, "un", 2.5);          // (Int, String, Float)
print(xs[0]);                    // index de type Int, vérifié
print(t.1);                      // les membres se comptent à partir de 0 : t.0, t.1, ...
var ys = xs;                     // les listes sont des valeurs : ys est une copie
push(ys, 4);                     // ajoute sur place ; xs ne change pas
ys[0] = 10;                      // remplace un élément
print(len(ys));                  // nombre d'éléments
```

* Tous les éléments d'une liste ont le même type : `[1, "a"]` est une erreur de
  compilation.
* Les listes sont des **valeurs** : affecter, transmettre ou renvoyer une liste
  ne crée jamais d'alias (la mémoire est partagée jusqu'à la première
  modification, puis copiée).
* `[]` prend son type du contexte : annotation d'un `let`, paramètre, type de
  retour, cible d'une affectation, ou l'autre côté d'un `==`. Sans contexte,
  c'est une erreur.
* `push(xs, v);` et `xs[i] = v;` demandent que `xs` soit une variable `var`. Ni
  un `let` ni un paramètre ne conviennent. L'affectation d'un élément marche
  aussi à travers les niveaux et les champs (`g[0][1] = v`, `p.items[0] = v`),
  mais `push` n'accepte qu'une variable. `xs[i] += 1` marche aussi, pour les listes
  et les dictionnaires : l'index est calculé une fois, puis la valeur, puis
  l'élément est lu.
* Un index hors de `0..len` (négatif compris) est une erreur à l'exécution. Une
  liste contient au plus 10 000 000 d'éléments. Le numéro d'un membre de tuple
  est vérifié à la compilation.
* `==` et `!=` comparent le contenu des listes et des tuples (selon IEEE 754 pour
  les `Float` : une liste qui contient `NaN` n'est jamais égale à elle-même).
  `<`, `>`, etc. ne s'y appliquent pas.
* `print` affiche `[1, 2]` et `(1, "a")` ; un texte est entre guillemets à
  l'intérieur d'une collection, et brut quand il est seul.

### `Result`

`Result<T, E>` est un type intégré pour les opérations qui peuvent échouer : il
contient soit `Ok(valeur)` avec un `T`, soit `Err(erreur)` avec un `E`. `T` et
`E` sont de n'importe quel type, `Unit` compris.

```
fn moitie(n: Int) -> Result<Int, String> {
    if n % 2 != 0 {
        return Err("impair : " + to_string(n));
    }
    return Ok(n / 2);
}

fn quart(n: Int) -> Result<Int, String> {
    return Ok(moitie(moitie(n)?)?);   // le premier `Err` est renvoyé aussitôt
}

match quart(6) {
    Ok(v) => { print(v); }
    Err(raison) => { print(raison); } // impair : 3
}
```

* **Construire.** `Ok(x)` et `Err(e)` (ou `Result::Ok(x)`). L'argument ne donne
  qu'un des deux types : le contexte doit donc donner le type entier, par une
  annotation, un paramètre, un type de retour, un champ ou l'élément d'une liste
  annotée. `let r = Ok(1);` et `print(Ok(1));` sont des erreurs. Écrivez `Ok()`
  ou `Err()` quand ce côté est `Unit`.
* **Examiner.** `Ok(p)` et `Err(p)` acceptent tous les motifs, et `match` doit
  couvrir les deux. Un côté `Unit` s'examine avec `Ok()` ou `Ok(_)`.
* **`?`.** `r?` est la valeur contenue dans `Ok` ; sur un `Err`, la fonction
  renvoie aussitôt cette erreur. Elle doit renvoyer un `Result` avec le *même*
  type d'erreur (pas de conversion automatique) ; `?` ne s'utilise donc pas hors
  d'une fonction. Il est plus prioritaire que tous les opérateurs : `-x?` veut
  dire `-(x?)`, et `await t?` veut dire `(await t)?`.
* `==` et `!=` comparent le contenu ; `print` affiche `Ok(3)`, `Err("raison")`,
  `Ok()`.
* **Tests.** `brique test` lance aussi les fonctions `test_*` qui renvoient un
  `Result` ; un `Err` fait échouer le test.
* **Résultats oubliés.** Une instruction dont la valeur est un `Result` donne un
  avertissement, car une erreur y passerait inaperçue.

| Fonction | Type | Remarque |
|---|---|---|
| `is_ok(r)`, `is_err(r)` | Result<T, E> → Bool | |
| `unwrap(r)` | Result<T, E> → T | sur un `Err`, arrête le programme avec une erreur qui montre sa valeur |
| `unwrap_or(r, autre)` | Result<T, E>, T → T | `autre` est calculé dans les deux cas |

Une fonction à vous qui porte un de ces noms (ou `Ok`, `Err`) passe avant ;
`Result::Ok` construit toujours. Ni une structure ni une énumération ne peut
s'appeler `Result`.

#### `attempt` : continuer après une erreur d'exécution

Une erreur à l'exécution, comme un index hors limites, arrête le programme. `attempt(f)`
appelle `f`, qui ne prend rien, et donne `Ok` de sa valeur, ou un `Err` qui dit ce qui
aurait arrêté le programme, et où :

```
match attempt(|| prix[place]) {
    Ok(p) => { print(p); }
    Err(raison) => { print("pas de prix : {raison}"); }
}
```

* Son type est `Result<T, String>` pour une fonction qui donne un `T`. Ce que `f` a déjà
  fait reste fait.
* C'est utile à un programme qui doit continuer quoi qu'il arrive, comme un serveur qui
  répond à d'autres visiteurs. Pour un échec prévisible, préférez une fonction qui donne
  un `Result`.
* `exit` termine toujours le programme, et la limite d'instructions aussi. Une erreur dans
  une autre tâche arrête le programme comme avant : écrivez `attempt` dans la tâche.
* Dans un exécutable et avec `--native`, la mémoire que `f` utilisait au moment de
  l'erreur n'est libérée qu'à la fin du programme.

### `Option`

`Option<T>` est un type intégré pour une valeur qui peut manquer : `Some(valeur)`
avec un `T`, ou `None`. `T` est de tout type sauf `Unit`.

```bq
fn premier_pair(xs: List<Int>) -> Option<Int> {
    for x in xs {
        if x % 2 == 0 {
            return Some(x);
        }
    }
    return None;
}

match premier_pair([1, 3, 4]) {
    Some(n) => print(n),        // 4
    None => print("aucun"),
}
```

* **Construire.** `Some(x)` prend le type de `x`. `None` a besoin du contexte,
  comme `[]`. `let x = None;` est une erreur. `Option::Some(x)` et
  `Option::None` marchent aussi.
* **Examiner.** `Some(p)` et `None` ; `match` doit couvrir les deux. Dans un
  motif, `None` est toujours la variante, jamais un nouveau nom.
* **`?`.** `o?` est la valeur contenue dans `Some` ; sur `None`, la fonction
  renvoie `None`. Elle doit renvoyer une `Option` (de n'importe quel type). `?`
  ne convertit pas entre `Option` et `Result`.
* `==` et `!=` comparent le contenu ; `print` affiche `Some(3)` et `None`.
* Il n'y a pas de `null` : un `T` contient toujours une valeur, et seule une
  `Option<T>` peut être vide. Une structure peut se contenir à travers une
  `Option` : `struct Noeud { valeur: Int, suivant: Option<Noeud> }`.

| Fonction | Type | Remarque |
|---|---|---|
| `is_some(o)`, `is_none(o)` | Option<T> → Bool | |
| `unwrap(o)` | Option<T> → T | sur `None`, arrête le programme avec une erreur |
| `unwrap_or(o, autre)` | Option<T>, T → T | `autre` est calculé dans les deux cas |

Une fonction à vous qui porte un de ces noms (ou `Some`) passe avant ;
`Option::Some` construit toujours. Ni une structure ni une énumération ne peut
s'appeler `Option`.

### Fonctions sur les listes

| Appel | Résultat |
|---|---|
| `sort(xs)` | une nouvelle liste triée ; éléments `Int`, `Float`, `String` ou `Bool`, ou d'un [autre type de nombres](#les-autres-types-de-nombres) (textes par code de caractère ; `NaN` en dernier) |
| `reverse(xs)` | une nouvelle liste à l'envers |
| `sum(xs)` | total d'une `List<Int>` (un dépassement est l'erreur `integer overflow in addition`) ou d'une `List<Float>` ; `0` ou `0.0` si elle est vide |
| `min(xs)`, `max(xs)` | plus petit, plus grand élément d'une `List<Int>` ou `List<Float>` ; une liste vide est une erreur à l'exécution |
| `range(a, b)` | `[a, a+1, .., b-1]`, vide quand `b <= a` |
| `slice(xs, debut, nombre)` | `nombre` éléments à partir de `debut` ; hors de la liste, c'est une erreur à l'exécution |

`map`, `filter`, `fold`, `any` et `all` prennent une fonction : voir
[Les fermetures](#les-fermetures).

Les listes sont des valeurs : ces fonctions renvoient de nouvelles listes et
laissent leur argument intact. Une fonction à vous qui porte un de ces noms passe
avant.

### Fonctions mathématiques

| Fonction | Types | Remarque |
|---|---|---|
| `abs(x)` | Int → Int, Float → Float | `abs` du plus petit `Int` est une erreur à l'exécution |
| `min(a, b)`, `max(a, b)` | deux Int ou deux Float | avec une liste, ce sont les fonctions sur les listes |
| `sqrt`, `floor`, `ceil`, `round`, `sin`, `cos`, `tan`, `ln`, `exp` | Float → Float | `round` arrondit les moitiés en s'éloignant de zéro ; `sqrt` d'un négatif donne NaN |
| `pow(x, y)` | Float, Float → Float | |

Pas de conversion implicite entre `Int` et `Float` : `sqrt(4)` est une erreur de
type. Une fonction à vous qui porte un de ces noms passe avant.

### Entrées et sorties

| Fonction | Type | Remarque |
|---|---|---|
| `read_line()` | → Result<String, String> | une ligne de l'entrée standard, sans `\n` ni `\r\n` ; `Err("end of input")` quand il n'y en a plus |
| `read_file(chemin)` | String → Result<String, String> | texte UTF-8 |
| `write_file(chemin, texte)` | String, String → Result<Unit, String> | crée ou remplace |
| `append_file(chemin, texte)` | String, String → Result<Unit, String> | crée si besoin |
| `file_exists(chemin)` | String → Bool | |

Les quatre fonctions sur les fichiers sont refusées (erreur à l'exécution) sans
`--allow-fs` ; voir [Permissions](#permissions).

Ce qui a été affiché l'est vraiment avant que `read_line` attende. Un échec
(fichier absent, pas de permission, texte qui n'est pas de l'UTF-8...) est un
`Err` avec un message, qui vient en partie du système : ne dépendez pas de son
texte exact. Dépasser la taille limite d'un texte reste une erreur à
l'exécution, sauf pour `read_line`. Une fonction à vous qui porte un de ces noms passe avant.

```
match read_file("notes.txt") {
    Ok(texte) => { print(texte); }
    Err(raison) => { print("pas de notes : " + raison); }
}
```

### Dossiers et chemins

| Fonction | Type | Remarque |
|---|---|---|
| `list_dir(chemin)` | String → Result<List<String>, String> | les noms contenus dans un dossier, triés |
| `create_dir(chemin)` | String → Result<Unit, String> | crée aussi les dossiers au-dessus ; s'il existe déjà, ce n'est pas une erreur |
| `remove_file(chemin)` | String → Result<Unit, String> | |
| `remove_dir(chemin)` | String → Result<Unit, String> | seulement un dossier vide |
| `rename(ancien, nouveau)` | String, String → Result<Unit, String> | remplace un fichier déjà là |
| `copy_file(source, copie)` | String, String → Result<Unit, String> | remplace un fichier déjà là |
| `is_dir(chemin)` | String → Bool | |
| `file_size(chemin)` | String → Result<Int, String> | en octets |
| `path_join(dossier, nom)` | String, String → String | avec le séparateur du système |
| `path_name(chemin)` | String → String | la dernière partie : `"a.txt"` pour `"docs/a.txt"` |
| `path_parent(chemin)` | String → String | le reste : `"docs"` |
| `path_extension(chemin)` | String → String | `"txt"` ; `""` s'il n'y en a pas |

Les huit premières demandent `--allow-fs`. Les fonctions `path_` ne travaillent
que sur le texte et ne demandent rien. Sous Windows, `/` et `\` séparent tous
deux les parties d'un chemin.

### Système

| Fonction | Type | Remarque |
|---|---|---|
| `args()` | → List<String> | les arguments du programme, sans son nom |
| `env_var(nom)` | String → Option<String> | demande `--allow-env` |
| `run_command(programme, arguments)` | String, List<String> → Result<(Int, String, String), String> | demande `--allow-run` |
| `exit(code)` | Int → Unit | termine le programme ; `code` va de 0 à 255 |
| `os_name()` | → String | `"linux"`, `"macos"`, `"windows"` |

`brique run outil.bq un deux` donne au programme `["un", "deux"]`. Écrivez `--`
avant les arguments si l'un d'eux commence par `-`, ou s'il n'y a pas de nom de
fichier : `brique run -- --vite`.

`run_command` attend la fin du programme, et donne son code de sortie (-1 si un
signal l'a arrêté), ce qu'il a écrit et ses erreurs. Il n'y a pas de shell : les
arguments arrivent tels quels, donc `*` ou `|` n'ont pas de sens particulier.
`Err` veut dire qu'il n'a pas pu démarrer ; un programme qui échoue est un `Ok`
avec un code différent de 0.

```
match run_command("git", ["status", "--short"]) {
    Ok((code, texte, erreurs)) => { if code == 0 { print(texte); } else { print(erreurs); } }
    Err(raison) => { print(raison); }
}
```

Ce qui a été affiché l'est vraiment avant `exit`, `run_command` et `sleep`. Le
vérificateur ne sait pas que `exit` ne revient jamais : une fonction qui doit
renvoyer une valeur a encore besoin d'un `return` après.

### Date, heure et hasard

| Fonction | Type | Remarque |
|---|---|---|
| `now()` | → Int | millisecondes depuis le 1970-01-01, temps universel |
| `clock()` | → Int | millisecondes depuis un début quelconque ; ne recule jamais |
| `sleep(millisecondes)` | Int → Unit | `await sleep(..)` laisse travailler les autres tâches |
| `format_date(temps)` | Int → String | `"2026-12-31T21:22:00Z"` |
| `parse_date(texte)` | String → Result<Int, String> | `"2026-12-31"`, seul ou suivi de `T` ou d'une espace et de `21:22` ou `21:22:00` |
| `date_parts(temps)` | Int → (Int, Int, Int, Int, Int, Int) | année, mois, jour, heure, minute, seconde |
| `random()` | → Float | de 0 à 1, 1 exclu |
| `random_int(début, fin)` | Int, Int → Int | de `début` à `fin`, `fin` exclue ; une erreur s'il n'y en a pas |

Les dates sont en temps universel. Pour l'heure d'un lieu, donnez son fuseau :
`format_date_in(now(), "Africa/Lubumbashi")`, ou `zone_offset` pour le décalage.
Les nombres au hasard conviennent aux jeux et aux échantillons, **pas** aux mots
de passe ni aux clés.

### Réseau

Trois types représentent ce qui est ouvert : `Connection` (TCP), `Listener`
(attend des connexions TCP) et `UdpSocket`.

| Fonction | Type | Remarque |
|---|---|---|
| `tcp_connect(hôte, port)` | String, Int → Result<Connection, String> | |
| `tcp_listen(hôte, port)` | String, Int → Result<Listener, String> | le port 0 en prend un libre |
| `tcp_accept(listener)` | Listener → Result<Connection, String> | attend la prochaine connexion, sans limite |
| `tcp_read(c)` | Connection → Result<String, String> | le texte arrivé, dès qu'il y en a |
| `tcp_read_line(c)` | Connection → Result<String, String> | la ligne suivante, sans `\n` ni `\r\n` |
| `tcp_write(c, texte)` | Connection, String → Result<Unit, String> | |
| `udp_open(hôte, port)` | String, Int → Result<UdpSocket, String> | le port 0 en prend un libre |
| `udp_send(u, hôte, port, texte)` | UdpSocket, String, Int, String → Result<Unit, String> | un message |
| `udp_receive(u)` | UdpSocket → Result<(String, String, Int), String> | un message : texte, hôte et port de l'expéditeur |
| `close(x)` | l'un des trois → Unit | fermer deux fois ne fait rien |
| `local_port(x)` | l'un des trois → Int | 0 une fois fermé |
| `remote_address(c)` | Connection → String | l'adresse de l'autre côté, comme `"203.0.113.7"` ; `""` une fois fermée |
| `set_timeout(x, millisecondes)` | Connection ou UdpSocket → Unit | 30 secondes au départ ; 0 attend sans fin |

Les fonctions qui ouvrent quelque chose demandent `--allow-net`. Les deux fonctions
de lecture donnent `Err("end of connection")` quand l'autre côté a fini. Ce qui
s'échange est du texte UTF-8 ; le reste est un `Err`.

Appelez `close` quand vous avez fini. Ce que vous oubliez se ferme quand plus
aucune variable ne le contient, au plus tard quand la fonction qui le contient se
termine.

Écouter sur `"127.0.0.1"` n'accepte que cet ordinateur ; `"0.0.0.0"` accepte tout
le réseau.

Précédées de `await`, les fonctions qui attendent laissent travailler les autres
tâches : un serveur peut répondre à plusieurs clients à la fois. Voir
[Attendre](#attendre-sans-arrêter-les-autres).

#### HTTP

| Fonction | Type |
|---|---|
| `http_get(url)` | String → Result<(Int, String), String> |
| `http_request(méthode, url, en_têtes, corps)` | String, String, Map<String, String>, String → Result<(Int, Map<String, String>, String), String> |
| `http_read(c)` | Connection → Result<(String, String, String, Map<String, String>, String), String> |
| `http_reply(c, statut, en_têtes, corps)` | Connection, Int, Map<String, String>, String → Result<Unit, String> |
| `http_receive(c, dossier, au_plus)` | Connection, String, Int → Result<(String, String, String, Map<String, String>, String, List<(String, String, String, Int)>), String> |
| `http_send_file(c, statut, en_têtes, chemin)` | Connection, Int, Map<String, String>, String → Result<Unit, String> |

`http_get` donne le statut et le corps, et suit jusqu'à 10 redirections.
`http_request` donne le statut, les en-têtes et le corps, et n'en suit aucune. Un
statut comme 404 est un `Ok` : `Err` veut dire qu'il n'y a pas eu de réponse
correcte.

Pour un serveur, `http_read` lit une requête sur une connexion acceptée : méthode,
chemin, paramètres, en-têtes et corps. `http_reply` y répond et ferme la connexion.
Le chemin et les paramètres sont tels qu'ils ont été envoyés : voir `url_decode` et
`url_query`.

Les noms des en-têtes reçus sont en minuscules ; les valeurs d'un en-tête répété
sont réunies par `, `. BRIQUE écrit lui-même `Content-Length` et `Connection`, et
refuse un en-tête qui contient un retour à la ligne. Un corps a la taille maximale
d'un texte.

**`https`** marche avec `http_get` et `http_request`, en TLS 1.2 et 1.3. Le certificat
du serveur est toujours vérifié, avec les autorités que connaît l'ordinateur et celles
de Mozilla ; un `Err` dit ce qui ne va pas. La variable `SSL_CERT_FILE` peut désigner
un fichier d'autres autorités. Ce que vous écrivez avec `tcp_write` ou `http_reply`
n'est pas chiffré : **un serveur BRIQUE ne parle pas `https`**, et il lui faut un autre
serveur devant lui sur Internet.

```
let listener = unwrap(tcp_listen("127.0.0.1", 8080));
loop {
    let visiteur = unwrap(tcp_accept(listener));
    match http_read(visiteur) {
        Ok((methode, chemin, parametres, en_tetes, corps)) => {
            print(http_reply(visiteur, 200, {}, "Vous demandez {chemin}"));
        }
        Err(raison) => { print(raison); close(visiteur); }
    }
}
```

`examples/server.bq` est un site complet.

#### URL

Ces fonctions ne demandent pas de permission.

| Fonction | Type | Remarque |
|---|---|---|
| `url_parse(texte)` | String → Result<(String, String, Int, String, String), String> | schéma, hôte, port, chemin, paramètres ; port 0 s'il n'est pas donné et que le schéma n'en a pas d'habituel |
| `url_encode(texte)` | String → String | `"a b"` donne `"a%20b"` |
| `url_decode(texte)` | String → Result<String, String> | |
| `url_query(paramètres)` | String → Map<String, String> | `"a=1&b=x+y"`, comme dans une adresse ou un formulaire ; la première valeur d'un nom répété |

### JSON

Le JSON est le format des réponses de la plupart des services en ligne. Une valeur
JSON est un `Json`, un `enum` fourni par BRIQUE :

| Variante | En JSON |
|---|---|
| `Json::Null` | `null` |
| `Json::Bool(Bool)` | `true`, `false` |
| `Json::Int(Int)` | un nombre entier qui tient dans un `Int` |
| `Json::Float(Float)` | tout autre nombre |
| `Json::Text(String)` | `"texte"` |
| `Json::List(List<Json>)` | `[1, 2]` |
| `Json::Object(Map<String, Json>)` | `{"nom": 1}` |

`match` s'utilise dessus comme sur tout `enum`. Ces fonctions ne demandent aucune
permission :

| Fonction | Type | Remarque |
|---|---|---|
| `json_parse(texte)` | String → Result<Json, String> | l'`Err` dit où le texte est faux |
| `json_text(j)` | Json → String | sur une ligne, les noms par ordre alphabétique |
| `json_pretty(j)` | Json → String | sur plusieurs lignes |
| `json_get(j, chemin)` | Json, String → Result<Json, String> | |
| `json_bool`, `json_int`, `json_string` | Json, String → Result<Bool, String>, … | un `Err` si c'est autre chose |
| `json_float(j, chemin)` | Json, String → Result<Float, String> | accepte aussi un `Int` |
| `json_list(j, chemin)` | Json, String → Result<List<Json>, String> | |

Un chemin est fait de noms et de positions séparés par des points :
`"results.0.name"`. Un chemin vide désigne la valeur elle-même. Un nom qui contient
un point s'atteint avec `match`.

Dans un texte de BRIQUE, une accolade s'écrit deux fois : `"{{\"a\": 1}}"`. Un nom donné
deux fois garde sa dernière valeur. Listes et objets peuvent s'emboîter 200 fois :
au-delà, `json_parse` donne un `Err` et `json_text` arrête le programme. Le JSON n'a pas
d'infini : `json_text` écrit `null`.

Un programme qui déclare son propre type `Json` le garde, et ne peut pas utiliser ces
fonctions.

`examples/weather.bq` demande la météo à un service en ligne.

### Bases de données

SQLite est dans `brique` et dans les programmes qui s'en servent : il n'y a rien à
installer. Une base de données est un seul fichier.

| Fonction | Type | Remarque |
|---|---|---|
| `sqlite_open(chemin)` | String → Result<Sqlite, String> | crée le fichier s'il le faut ; `":memory:"` ne garde rien ; demande `--allow-fs` |
| `sqlite_run(db, sql, valeurs)` | Sqlite, String, List<Json> → Result<Int, String> | combien de lignes ont changé |
| `sqlite_query(db, sql, valeurs)` | Sqlite, String, List<Json> → Result<List<Map<String, Json>>, String> | les lignes ; chacune donne ses colonnes par leur nom |
| `close(db)` | Sqlite → Unit | se fait aussi quand plus rien ne l'utilise |

```brique
let db = sqlite_open("boutique.db")?;
sqlite_run(db, "INSERT INTO fruits (nom, prix) VALUES (?, ?)", [Json::Text(nom), Json::Int(500)])?;
for ligne in sqlite_query(db, "SELECT nom FROM fruits WHERE prix < ?", [Json::Int(1000)])? {
    print(json_string(ligne["nom"], "")?);
}
```

Chaque `?` du texte SQL prend la valeur suivante de la liste. Ne mettez jamais une valeur
dans le texte avec `{..}` : la personne qui l'a choisie pourrait y écrire son propre SQL.
SQLite n'a pas de Bool : `true` est gardé comme 1. Une liste ou un objet est refusé :
`json_text` en fait un texte. Des octets qui ne sont pas du texte ne peuvent pas être lus.

Un appel exécute une seule instruction. `REFERENCES` est vérifié, et `lower` et
`upper` connaissent toutes les lettres, comme `to_lower`. Pour des changements qui
vont ensemble, exécutez `BEGIN`, puis `COMMIT`, ou `ROLLBACK` pour les annuler. Si un autre
programme écrit dans le fichier, un appel attend jusqu'à 5 secondes. Les autres tâches ne
travaillent pas pendant un appel.

`examples/contacts.bq` garde une liste de personnes.

### Mots de passe et secrets

| Fonction | Type | Remarque |
|---|---|---|
| `password_hash(mot_de_passe)` | String → Result<String, String> | le texte à garder à la place du mot de passe |
| `password_check(mot_de_passe, gardé)` | String, String → Result<Bool, String> | `Err` si `gardé` ne vient pas de `password_hash` |
| `secret_token()` | → Result<String, String> | 64 lettres et chiffres impossibles à deviner, venus du système |
| `sha256(texte)` | String → String | le SHA-256 d'un texte, en hexadécimal ; rapide, donc pas pour les mots de passe |
| `totp_code(cle, instant)` | String, Int → Result | le code à six chiffres d'une application d'authentification |

Ne gardez jamais un mot de passe lui-même. `password_hash` utilise PBKDF2-HMAC-SHA256,
avec 600 000 tours et un sel au hasard : deux résultats pour le même mot de passe sont
différents, et le retrouver prendrait des années. Ces deux fonctions sont lentes exprès,
une fraction de seconde : avec `await`, les autres tâches travaillent pendant ce temps.

`http_send_file` répond avec un fichier tel quel, comme une image. Il demande aussi
`--allow-fs`. Donnez son `Content-Type`. Un `Err` à cause du fichier laisse la connexion
ouverte, pour répondre autre chose.

`http_receive` est `http_read` pour un formulaire avec des fichiers
(`enctype="multipart/form-data"`). Il demande aussi `--allow-fs`. Les fichiers vont dans
`dossier`, sous des noms impossibles à deviner. La dernière valeur en donne la liste : le
champ, le nom que le visiteur donne au fichier, son chemin et sa taille. Les autres champs
sont dans le corps, pour `url_query`. Une telle demande a `au_plus` ce nombre d'octets,
tous en mémoire un instant ; les fichiers d'une plus grande ne sont pas gardés. N'utilisez
jamais comme chemin le nom donné par le visiteur. C'est au programme d'enlever ces fichiers.

`image_clean(de, vers)`, String, String → Result<(String, Int, Int), String>, copie une
image et donne son format (`"jpeg"`, `"png"`, `"gif"` ou `"webp"`), sa largeur et sa hauteur.
Tout le reste donne un `Err`, quel que soit son nom. La copie se voit pareil, mais n'a pas
ce que les téléphones et les applications cachent dans un fichier JPEG, PNG ou WebP, comme
le lieu où une photo a été prise. La construction du fichier est vérifiée, pas ses
couleurs. Il faut `--allow-fs`.

`image_resize(de, vers, au_plus)`, String, String, Int → Result<(String, Int, Int),
String>, fait de même, et la copie a au plus ce nombre de points de chaque côté (1 à
20000). Elle n'agrandit jamais une image. Une photo devient un JPEG, remis à l'endroit ; une
image transparente ou un dessin, un PNG : le format donné est celui de la copie. Une image
qui bouge garde sa taille. Une image a au plus 64 millions de points ; une telle image
prend 400 Mo de mémoire un instant, et une seule est réduite à la fois. Avec `await`, les
autres tâches travaillent pendant ce temps.

### Permissions

| Option | Permet |
|---|---|
| `--allow-fs` | de lire et changer des fichiers et dossiers |
| `--allow-env` | `env_var` |
| `--allow-run` | `run_command` : les programmes lancés peuvent tout faire |
| `--allow-net` | d'utiliser le réseau, dans les deux sens |
| `--allow-ffi` | d'appeler du C |

`brique run`, `test` (sauf `--allow-ffi`) et `build` les acceptent. Sans l'option,
l'appel est une erreur à l'exécution. Un exécutable garde celles de sa
construction. Le REPL n'en donne aucune.

### Fonctions C (`extern`)

```
extern fn labs(x: Int) -> Int;                       // de la bibliothèque C
extern "libm.so.6" fn hypot(a: Float, b: Float) -> Float;
```

`extern fn` déclare une fonction écrite en C. Elle s'appelle comme les autres (et
peut être `pub`, et importée d'un module). Le texte facultatif nomme la
bibliothèque à charger (tout ce que `dlopen` accepte) ; sans lui, le nom est
cherché dans le programme lui-même, qui contient la bibliothèque C mais pas
forcément libm.

Seuls des nombres passent :

| Déclaré | Type C | Vu de BRIQUE |
|---|---|---|
| `Int` | `int64_t` ; `long` sous Linux et macOS, `long long` sous Windows | `Int` |
| `Int32` | `int` | `Int32` |
| `Float` | `double` | `Float` |
| `Unit` (retour seulement) | `void` | `Unit` |

Au plus 4 paramètres ; ni textes, ni pointeurs, ni `Bool`, ni structures, ni
fonctions à nombre variable d'arguments (`printf`).

**Sécurité.** BRIQUE ne peut pas vérifier qu'une fonction C a bien la signature
déclarée, et le code C peut tout faire. `extern` est donc votre promesse, et les
appels sont refusés sans `brique run --allow-ffi`. Un appel avec une mauvaise
déclaration a un comportement indéfini. Un exécutable demande
`brique build --allow-ffi`. `extern` n'est pas un mot réservé : il ne commence une
déclaration que devant `fn` ou un texte.

### Les tâches (`async`, `await`)

```
async fn ouvrier(nom: String, n: Int) -> Int { ... yield_now(); ... }

let a = ouvrier("a", 3);       // crée une tâche, renvoie une `Task<Int>`
print(await a);                // l'attend, et donne l'`Int`
```

Les tâches sont coopératives et sur un seul fil : pas de parallélisme, pas
d'interruption forcée. Appeler une `async fn` crée une tâche sans la lancer. Une
tâche n'avance que lorsque celle en cours attend avec `await` ou appelle
`yield_now()`. Les tâches prêtes passent dans l'ordre où elles le sont devenues :
l'ordre d'affichage est donc toujours le même. Le programme principal est
lui-même une tâche : `await` est permis partout. Attendre une tâche finie donne
une copie de son résultat ; on peut donc l'attendre plusieurs fois.

- `Task<T>` est un type comme un autre (`List<Task<Int>>`, paramètres...). Elle
  s'affiche `<task>`. `==` et `!=` sont refusés sur une tâche et sur toute valeur
  qui en contient une.
- Une tâche jamais attendue peut ne jamais finir : à la fin du programme, les
  tâches inachevées sont abandonnées.
- Une erreur à l'exécution dans une tâche arrête tout le programme.
- Limites : 100 000 tâches inachevées, 10 000 000 au total (les résultats sont
  gardés jusqu'à la fin) et 1 000 000 d'appels en cours dans l'ensemble des
  tâches.
- Une tâche ne peut attendre que celles qu'elle a créées ou reçues : elles ne
  peuvent pas s'attendre en cercle.
- Une fonction qui attend arrête toutes les tâches, sauf si `await` est écrit
  devant ; voir ci-dessous.
- `brique test` attend les fonctions `async fn test_*`.
- En code natif, chaque tâche a une pile de 64 Mo, dont seule la partie utilisée
  occupe de la mémoire ; voir [Le code natif](natif.md).

#### Annuler une tâche

```
let page = telecharger();       // une tâche
await sleep(2000);
if !is_done(page) { cancel(page); }
```

* `cancel(tache)` arrête une tâche qui n'a pas fini et donne `true` ; sur une
  tâche qui a son résultat, ou déjà annulée, elle ne fait rien et donne `false`.
  `is_done(tache)` et `is_cancelled(tache)` disent où elle en est.
* Une tâche annulée ne repart jamais : rien de ce qui suit l'`await` ou le
  `yield_now()` où elle se trouve n'est exécuté, et un `attempt` autour n'en
  voit rien. Ce qu'elle tient est libéré.
* Elle n'a pas de résultat : un `await` sur elle, avant ou après, est une erreur
  à l'exécution, qu'`attempt` peut rattraper.
* Les tâches qu'elle a créées continuent : annulez-les aussi s'il le faut.
* Ce qu'elle attendait peut encore arriver : une connexion qui arrive pour un
  `tcp_accept` annulé est fermée, et ce qu'une lecture annulée reçoit est perdu.
* Une tâche ne peut pas s'annuler elle-même : elle retourne.

#### Attendre sans arrêter les autres

`await` s'écrit aussi devant les fonctions de BRIQUE qui attendent quelque chose de
l'extérieur. Le résultat est le même, et les autres tâches travaillent pendant ce
temps :

```
async fn accueillir(visiteur: Connection) {
    match await http_read(visiteur) {
        Ok((methode, chemin, parametres, en_tetes, corps)) => {
            await http_reply(visiteur, 200, {}, "Vous demandez {chemin}");
        }
        Err(raison) => { close(visiteur); }
    }
}
loop {
    accueillir(unwrap(await tcp_accept(listener)));    // sans await : au suivant
}
```

* Ces fonctions sont `sleep`, `read_line`, `run_command`, `tcp_connect`,
  `tcp_accept`, `tcp_read`, `tcp_read_line`, `tcp_write`, `udp_send`,
  `udp_receive`, `http_get`, `http_request`, `http_read` et `http_reply`.
* `await http_read(c)?` veut dire `(await http_read(c))?`.
* Votre code reste sur un seul fil, et une autre tâche ne prend la main qu'à un
  `await` ou un `yield_now()` : entre les deux, personne ne change vos variables.
* Les tâches reprennent dans l'ordre où leurs attentes finissent, qui n'est pas
  toujours le même.
* Une tâche peut lire une connexion pendant qu'une autre y écrit. `close` met fin à
  ce que d'autres tâches y attendent.
* Chacun de ces appels compte comme une tâche dans les limites ci-dessus, et occupe
  un fil du système pendant l'attente (sauf `sleep`).

### Dictionnaires et ensembles

Les clés (et les éléments d'un ensemble) sont des entiers, `String`, `Char` ou
`Bool`. Les deux sont ordonnés par clé : l'affichage, `keys` et `for` donnent
toujours le même ordre. Ce sont des valeurs, comme les listes.

```
var ages: Map<String, Int> = {"bob": 30, "alice": 25};
ages["carol"] = 41;          // ajoute ou remplace (var seulement)
print(ages["alice"]);        // 25 ; une clé absente est une erreur à l'exécution
print(contains(ages, "x"));  // false
print(keys(ages));           // ["alice", "bob", "carol"]
print(values(ages));         // [25, 30, 41]
remove(ages, "bob");         // une clé absente est ignorée
var s: Set<Int> = {};        // `{}` a besoin d'un type (dictionnaire ou ensemble)
insert(s, 3);
for x in s { print(x); }     // en ordre croissant ; `keys(m)` pour un dictionnaire
print(len(s));
```

Un `{...}` n'est pas reconnu directement dans l'en-tête d'un `if`, `while` ou
`for` : mettez-le entre parenthèses. `m[k] += v` demande que la clé existe.

### `match` comme expression

Là où l'on attend une valeur, chaque branche de `match` est une expression, les
branches sont séparées par des virgules, et toutes ont le même type (pas `Unit`).
Tous les cas doivent être couverts. Au début d'une instruction, `match` est
toujours la forme instruction (les branches sont des instructions ou des blocs).

```
let genre = match n { 0 => "zéro", 1 | 2 => "petit", _ => "grand" };
```

### Motifs de structures

Un motif de structure nomme la structure et examine ses champs :
`Point { x: 0, y }`. `f` seul crée une variable `f` ; `..` ignore les autres
champs. Sans `..`, tous les champs doivent être écrits. Ces motifs s'imbriquent
dans les autres, et comptent dans la vérification des cas.

## Les modules

Un programme est un fichier principal et les modules qu'il importe.
`import a::b;` (ou `import a.b;`) charge `a/b.bq`, cherché à partir du **dossier
du fichier principal** (pas de celui qui importe), et le rend accessible sous son
dernier nom, `b` :

```
// main.bq
import geo::formes;
let p = formes::Point { x: 1, y: 2 };
print(formes::aire(formes::Forme::Cercle(2.0)));
match p { formes::Point { x, .. } => { print(x); } }
```

* La bibliothèque standard est toujours disponible, sans préfixe. Ces imports
  sont acceptés pour dire ce qu'un fichier utilise, et ne changent rien : `math`,
  `strings`, `collections` (et `collections.List`, `.Map`, `.Set`), `io`,
  `filesystem`, `system.files`, `system`, `paths`, `time`,
  `random`, `networking` et `json`. Un module à vous du même nom passe avant (un
  script, avec des instructions au premier niveau, ne compte pas).
* Un nom préfixé marche partout : fonctions (`b::f(x)`), structures et types
  (`b::P { .. }`, `x: b::P`), énumérations (`b::E::V(..)`) et motifs. Dans le
  module lui-même, on n'écrit pas de préfixe.
* Seul ce qui est `pub` (`pub const`, `pub fn`, `pub struct`, `pub enum`,
  `pub trait`, et `pub fn` dans un `impl`) sert dans les autres modules ; tous les
  champs d'une structure publique sont accessibles.
* Un module ne contient que des déclarations et des `import` ; les instructions
  vont dans le fichier principal. Les imports viennent avant le code qui les
  utilise.
* Les imports peuvent former un cercle. Deux imports qui finissent par le même
  nom dans un fichier sont une erreur. Un chemin a au plus 8 parties, un
  programme au plus 256 modules.
* Les erreurs donnent le fichier et la ligne du module. `print` affiche un type
  par son nom court (`Point { .. }`), les erreurs par son nom complet
  (`geo::formes::Point`).

### Les paquets

Quand la première partie d'un import est une dépendance du paquet auquel le
fichier appartient, l'import mène à cette dépendance :

| Import | Fichier |
|---|---|
| `import geo;` | `lib.bq` du paquet `geo` |
| `import geo::formes;` | `formes.bq` du paquet `geo` |

* Un paquet nommé `geo-formes` s'importe `geo_formes`.
* Dans un paquet, les imports partent de son propre dossier source et de ses
  propres dépendances. Il ne voit ni les modules du programme qui l'utilise, ni
  les paquets qu'il ne déclare pas. `import lib;` est son propre `lib.bq`.
* Une dépendance et un module qui répondent au même import sont une erreur.
* Un fichier hors du dossier source, comme un test, peut importer le projet par
  son nom : `import mon_app::outils;`.
* Dans les erreurs, un `@` au début (`@outils::Point`) signale un paquet dont le
  projet ne dépend pas directement.

Voir [Stone](stone.md) pour `brique.toml` et `brique.lock`.

### Les avertissements

Le compilateur les écrit sur la sortie d'erreur et compile quand même. Il
prévient de :

* une variable qui n'est jamais lue, même si on lui donne des valeurs ;
* une fonction privée que rien n'atteint depuis le code principal, une fonction
  `pub`, une méthode, `main` ou une fonction `test_` ;
* l'instruction placée après `return`, `break` ou `continue` ;
* une branche de `match` qui ne peut jamais servir parce que les précédentes
  couvrent tout (par exemple après `_`) ;
* un `Result` oublié.

Une variable ou une fonction dont le nom commence par `_` n'est pas signalée.
Les paramètres ne le sont jamais, et rien n'est dit sur les fichiers des
paquets.

### Les structures

```
struct Point { x: Int, y: Int }          // premier niveau seulement ; 1 à 255 champs

let p = Point { x: 1, y: 2 };            // chaque champ une fois, dans n'importe quel ordre
print(p.x);                              // lire un champ
var q = p;                               // une copie : les structures sont des valeurs
q.x = 10;                                // modifier un champ d'une structure `var`
q.y += 1;                                // marche aussi avec +=, -=, ...
print(p == q);                           // compare le contenu
```

* Pour que `if x == Nom { ... }` ne soit pas ambigu, une structure n'est pas
  reconnue directement dans l'en-tête d'un `if`, `while` ou `for` : mettez-la
  entre parenthèses.
* Les champs sont calculés dans l'ordre de la *déclaration*, pas dans celui où
  ils sont écrits.
* `p.f = v` demande que `p` soit un `var` ; les niveaux comme `a.b.c = v`
  marchent aussi.
* Une structure peut se contenir elle-même, à condition que des valeurs finies
  existent, par exemple à travers une `List`. Un type a au plus 64 niveaux, un
  programme au plus 1000 structures. Leur nom ne peut pas être celui d'un type
  intégré.
* `print` affiche `Point { x: 1, y: 2 }` ; les textes y sont entre guillemets.

### Les méthodes

`impl` ajoute des fonctions à une structure ou à une énumération :

```bq
struct Cercle { rayon: Float }

impl Cercle {
    fn new(rayon: Float) -> Cercle {       // fonction associée
        return Cercle { rayon: rayon };
    }

    fn aire(self) -> Float {               // méthode
        return 3.14159 * self.rayon * self.rayon;
    }

    fn agrandi(self, k: Float) -> Cercle {
        var copie = self;
        copie.rayon *= k;
        return copie;
    }
}

let c = Cercle::new(2.0);
print(c.aire());
print(c.agrandi(2.0).rayon);               // 4.0
```

* Une méthode prend `self` en premier, sans type, et s'appelle `valeur.nom(..)`.
  Une fonction sans `self` s'appelle `Type::nom(..)` ; une méthode peut aussi
  s'appeler ainsi, avec la valeur en premier (`Cercle::aire(c)`).
* On ne peut pas affecter `self` : les valeurs sont copiées. Une méthode qui
  « modifie » travaille sur `var copie = self;` et la renvoie.
* `impl` s'écrit au premier niveau du module qui déclare le type. Un type peut
  avoir plusieurs `impl`, mais chaque nom une seule fois ; une énumération ne peut
  pas avoir une fonction du nom d'une de ses variantes.
* Un champ et une méthode peuvent avoir le même nom : `p.x` lit le champ, `p.x()`
  appelle la méthode.
* Une méthode peut être `async`. Elle est privée à son module sans `pub fn`.
* Les types intégrés n'ont pas de méthodes : écrivez `len(xs)`, pas `xs.len()`.

### Les traits

Un trait est une liste de méthodes que plusieurs types fournissent. Une méthode
qui a un corps est une méthode par défaut, gardée par les types qui n'écrivent
pas la leur :

```bq
trait Forme {
    fn aire(self) -> Int;                       // obligatoire
    fn decrire(self) -> String {                // par défaut
        return "forme d'aire {self.aire()}";
    }
}

struct Carre { cote: Int }

impl Forme for Carre {
    fn aire(self) -> Int { return self.cote * self.cote; }
}

fn total(formes: List<Forme>) -> Int {
    var somme = 0;
    for f in formes { somme += f.aire(); }
    return somme;
}

print(Carre { cote: 3 }.decrire());             // forme d'aire 9
print(total([Carre { cote: 1 }, Carre { cote: 2 }]));   // 5
```

* `impl Trait for Type` demande une structure ou une énumération déclarée dans le
  même module (le trait peut venir d'un autre : `module::Trait`). Il fournit
  toutes les méthodes obligatoires, avec les mêmes types, et rien que le trait ne
  déclare pas.
* Toute méthode d'un trait prend `self` en premier. Elle ne peut pas encore être
  `async`, et un trait n'a ni fonctions associées, ni constantes, ni types.
* Un type n'a qu'une méthode de chaque nom : deux traits, ou un trait et un
  `impl` du type, ne peuvent pas lui donner chacun `aire`.
* Le nom d'un trait est aussi un type. Là où ce type est attendu (paramètre,
  retour, champ, variable annotée, élément d'une `List<Forme>`, `Some(..)`), une
  valeur d'un type qui le réalise est acceptée. C'est la seule conversion qui ne
  s'écrit pas. Elle vaut pour une valeur, pas pour ce qui la contient : une
  `List<Carre>` n'est pas une `List<Forme>`, et `[carre, cercle]` a besoin de
  l'annotation `List<Forme>`.
* On ne revient pas en arrière : une valeur vue à travers un trait n'offre que
  les méthodes du trait, et `match` ne peut pas dire de quel type elle est.
* Un corps par défaut est vérifié une seule fois, et voit `self` comme le trait :
  il peut appeler ses méthodes, pas lire les champs d'un type particulier.
* `print` affiche la valeur elle-même. `==` est vrai pour le même type et le même
  contenu.
* Les méthodes d'un trait sont aussi visibles que lui : `pub trait` les rend
  utilisables ailleurs.
* Un trait a au plus 255 méthodes, au plus 255 types le réalisent, et un programme
  a au plus 10 000 méthodes de traits. Un appel à travers un trait essaie les
  types l'un après l'autre.

### Les fonctions génériques

Une fonction peut prendre des types en paramètres, entre `<` et `>` après son
nom. `T: Forme` exige un trait ; on en joint plusieurs avec `+`.

```
fn plus_grande<T: Forme>(formes: List<T>) -> Option<T> { .. }
fn paire<A, B>(a: A, b: B) -> (A, B) { return (a, b); }

plus_grande([Cercle { r: 1.0 }])  // T est Cercle
paire(1, "un")                    // A est Int, B est String
```

* **On n'écrit jamais les types à l'appel.** Ils sont déduits des arguments, de
  gauche à droite, puis du type attendu (`let x: List<Int> = vide();`). Si rien
  ne les donne, c'est une erreur. Chaque paramètre de type doit apparaître dans
  un paramètre ou dans le type de retour.
* **Le corps est vérifié une fois, à part.** Une valeur de type `T` peut être
  rangée, transmise, renvoyée, comparée avec `==` et `!=`, affichée et
  interpolée. On n'en sait rien d'autre, sauf les méthodes des traits exigés, et
  qu'elle est acceptée là où l'un d'eux est attendu.
* **Chaque ensemble de types a sa propre copie**, entièrement typée : l'appel
  d'une méthode sur `T` est direct.
* Le nom d'un trait peut être le type donné à `T` : `plus_grande(formes)` avec
  une `List<Forme>` choisit chaque méthode à l'exécution.
* `T` ne peut être `Unit` que s'il est dans un `Result`, ou s'il est ce que donne
  une fonction : `fn deux<T>(f: fn() -> Result<T, String>) -> Result<T, String>`.
  Il ne peut pas être un type qui contient des tâches ;
  `List<Task<T>>` convient comme paramètre, car `T` est alors le résultat.
* Les méthodes d'un `impl Type` peuvent être génériques ; celles d'un trait et
  les fonctions `extern`, non.
* Limites : 1000 copies et 4 Mio de source copiée par programme, et 64 types à
  l'intérieur d'un argument de type. Cette dernière refuse une fonction qui
  s'appelle avec un type toujours plus grand.

### Structures et enums génériques

```
struct Paire<A, B> { premier: A, second: B }
enum Arbre<T> { Feuille, Noeud(Arbre<T>, T, Arbre<T>) }

impl<A, B> Paire<A, B> {
    fn inverse(self) -> Paire<B, A> {
        return Paire { premier: self.second, second: self.premier };
    }
}

let p = Paire { premier: 1, second: "un" };   // Paire<Int, String>
let a: Arbre<Int> = Arbre::Feuille;
print(p.inverse());                           // Paire { premier: "un", second: 1 }
```

* **Chaque ensemble de types est un type à part** : une `Paire<Int, Int>` n'est
  pas acceptée là où l'on attend une `Paire<String, Int>`. `print` affiche le nom
  sans les types.
* **Les types s'écrivent dans les types** (`Paire<Int, String>`), jamais à la
  construction ni à l'appel : ils sont déduits des valeurs, puis du type attendu.
* **Les traits exigés s'écrivent sur les `impl` et les fonctions**, pas sur la
  déclaration : `impl<T: Forme> Boite<T> { .. }` donne ses méthodes aux `Boite<T>`
  dont `T` réalise `Forme`.
* `impl<..>` reprend tous les paramètres du type, dans l'ordre. Il n'y a pas de
  méthodes pour un ensemble de types particulier, et **un trait ne peut pas encore
  être réalisé pour un type générique**.
* Les motifs nomment le type seul : `Arbre::Noeud(g, v, d)`,
  `Paire { premier, .. }`.
* Chaque paramètre sert dans un champ ou une variante. Un argument de type ne peut
  être ni `Unit`, ni contenir des tâches.
* Limites : chaque ensemble de types compte parmi les 1000 structures, enums et
  traits d'un programme, leurs champs et valeurs font au plus 10 000 au total, et
  un type dont le nom grandit sans fin (`Mal<Mal<..>>`) est refusé.

### Enums et `match`

```
enum Forme { Cercle(Float), Rect(Float, Float), Vide }    // 1 à 255 variantes

let f = Forme::Rect(2.0, 3.0);          // sans valeur : Forme::Vide (sans parenthèses)
match f {
    Forme::Cercle(r) => { print(r); }   // r reçoit la valeur
    Forme::Rect(_, _) | Forme::Vide => { }    // les alternatives ne créent pas de noms
}                                        // tous les cas sont couverts
```

* Une variante porte de 0 à 255 valeurs. `print` affiche `Forme::Rect(2.0, 3.0)` ;
  `==` et `!=` comparent le contenu.
* `match valeur { motif => corps ... }` est une **instruction**. Un corps est un
  bloc `{ ... }`, ou une instruction écrite sans son `;` et suivie d'une `,`
  (facultative avant la dernière `}`, et après `if`, `match` ou une boucle).
  `let` et `var` demandent un bloc. Pour en sortir une valeur, affectez un `var`
  ou utilisez `return`. La valeur est calculée une fois, et la première branche
  dont le motif convient s'exécute.

  ```
  match resultat {
      Ok(valeur) => print(valeur),
      Err(erreur) => print(erreur)
  }
  ```
* Motifs : `_` (n'importe quoi), un nom (reçoit la valeur, non modifiable),
  entiers, booléens, caractères et textes (entiers négatifs permis, pas de
  `Float`), tuples `(p1, p2)`, variantes `E::V` et `E::V(p1, ...)`, `Ok(p)` et
  `Err(p)`, [structures](#motifs-de-structures), et alternatives `p1 | p2` (qui ne
  créent pas de noms).
* Un `match` doit couvrir **tous les cas**, sinon le programme est refusé (`Int`
  et `String` demandent `_` ou un nom ; `Bool` ses deux valeurs ; une énumération
  toutes ses variantes). Une fonction dont toutes les branches font `return` n'a
  donc pas besoin d'un `return` après. Pour un `match` énorme, le compilateur
  renonce avec une erreur plutôt que de calculer sans fin.
* Une énumération peut se contenir : `enum Chaine { Fin, Maillon(Int, Chaine) }`.
  Une variante doit pouvoir arrêter la répétition, sinon le type est refusé.
  L'affichage montre au plus 200 niveaux (`...` au-delà).
* `break` et `continue` dans une branche concernent la boucle qui l'entoure.

### Les nombres à virgule

`Float` est un nombre IEEE 754 binary64. Il s'écrit avec une partie décimale ou un
exposant : `1.5`, `0.25`, `1e3`, `2.5e-3` (`1.` et `.5` ne sont pas acceptés ; un
nombre trop grand est une erreur de compilation).

Un calcul sur des `Float` n'échoue jamais : un dépassement donne `inf` ou `-inf`,
`x / 0.0` donne `inf`, `-inf` ou `NaN`, et `%` est le `fmod` du C (le résultat a
le signe du nombre divisé). `NaN` n'est égal à rien, pas même à lui-même, et toute
comparaison d'ordre avec lui est fausse. `-0.0 == 0.0` est vrai. L'affichage est
le plus court qui redonne la même valeur, toujours avec `.0` ou un exposant :
`3.0`, `0.30000000000000004`, `1e21`, `-0.0`, `inf`, `NaN`.

**Aucune conversion implicite entre `Int` et `Float`** : `1 + 2.5` et
`let x: Float = 1;` sont des erreurs de compilation. Utilisez :

* `to_float(i)` : de `Int` à `Float` ; au-delà de 2^53, arrondi au plus proche.
* `to_int(f)` : de `Float` à `Int`, en coupant vers zéro (`to_int(-2.9)` donne
  `-2`). `NaN`, les infinis et les valeurs hors de `Int` sont une erreur à
  l'exécution.

`to_float`, `to_int` et `print` ne peuvent pas être redéfinis.

### Les autres types de nombres

| Type | Valeurs |
|---|---|
| `Int8`, `Int16`, `Int32` | entiers signés de 8, 16 et 32 bits |
| `UInt8`, `UInt16`, `UInt32` | entiers sans signe de 8, 16 et 32 bits |
| `UInt` | entiers sans signe de 64 bits, jusqu'à 18446744073709551615 |
| `Float32` | IEEE 754 binary32 |

`Int64`, `UInt64`, `Float64` et `Byte` sont d'autres noms de `Int`, `UInt`,
`Float` et `UInt8` : ce sont les mêmes types.

```
let niveau: UInt8 = 200;
let suivant = niveau + 1;          // UInt8
let rapport: Float32 = 0.1;
let n = to_int(niveau) * 1000;     // Int
```

* Un `_` peut séparer deux chiffres : `1_000_000`.
* **Un nombre écrit prend le type que veut le contexte** : annotation, paramètre,
  champ, ou autre côté d'un opérateur. Seul, c'est un `Int` ou un `Float`. S'il
  n'entre pas, c'est une erreur de compilation (`let b: Byte = 300;`). Un entier
  écrit n'est jamais un `Float`.
* **Deux types différents ne se mélangent jamais**, même `Int8` et `Int16`.
  Convertissez avec `to_` et le nom du type en minuscules : `to_int`, `to_int8`,
  `to_uint`, `to_uint32`, `to_byte`, `to_float`, `to_float32`... Un nombre à
  virgule est coupé vers zéro.
* **Les calculs sont vérifiés**, comme pour `Int` : un résultat hors limites est
  une erreur à l'exécution, comme une conversion impossible. `-` devant une valeur
  demande un type signé. `Float32` suit IEEE 754 et n'échoue jamais.
* Tous peuvent être des clés et des éléments d'ensemble, sauf les nombres à
  virgule. `sort` les accepte tous. `sum`, `min`, `max`, `abs`, les fonctions
  mathématiques, les index et `for i in a..b` ne prennent que `Int` (ou `Float`).
* Une fonction à vous qui porte le nom d'une conversion passe avant, sauf
  `to_int` et `to_float`.

### Les caractères

`Char` est un caractère Unicode, entre apostrophes : `'a'`, `'é'`, `'\n'`,
`'\''`, `'\u{1F600}'`.

* Les caractères se comparent par leur code. Pas de calcul : `to_int(c)` donne le
  code, et `to_char(n)` le caractère, ou une erreur à l'exécution s'il n'existe
  pas.
* `chars(s)` donne la `List<Char>` d'un texte, `from_chars(cs)` le texte d'une
  liste, et `bytes(s)` ses octets UTF-8, en `List<UInt8>`.
* `match` accepte les caractères comme motifs.

### Les calculs sur les entiers

Ils sont *vérifiés*. `+ - * / %` et le `-` devant une valeur donnent une erreur à
l'exécution en cas de dépassement (`9223372036854775807 + 1`) ; ils ne
recommencent jamais à l'autre bout. Diviser par zéro est une erreur à
l'exécution. La division coupe vers zéro ; le reste a le signe du nombre divisé.

Les places imbriquées s'affectent aussi : `o.dedans.n = 1`, `grille[i][j] = v`,
`m["k"].n += 1`. Les index sont calculés une fois. `push`, `insert` et `remove`
demandent toujours le nom d'une variable.

## Déclarations et portée

`let nom [: Type] = expr;` crée une variable non modifiable ;
`var nom [: Type] = expr;` en crée une modifiable. La valeur de départ est
obligatoire. Sans annotation, le type en est déduit ; avec une annotation, elle
doit avoir exactement ce type.

Une variable existe de la fin de sa déclaration à la fin du bloc (un corps de
boucle est un bloc, neuf à chaque tour). Redéclarer un nom dans le *même* bloc est
une erreur ; un bloc intérieur peut cacher un nom extérieur. La valeur de départ
ne peut pas utiliser le nom déclaré.

### Séparer une valeur

Un motif sépare les parties d'une valeur :

```
let (quotient, reste) = diviser(17, 5);
let (_, (nom, _)) = (1, ("Ada", true));      // `_` ignore une partie
let Point { x, y: hauteur } = p;             // x, et y sous un autre nom
var (a, b) = (1, 2);                         // les deux peuvent changer
let (noms, ages): (List<String>, Map<String, Int>) = ([], {});
```

Les motifs sont ceux de [`match`](#enums-et-match), mais ils doivent convenir à
toutes les valeurs du type : `let Some(x) = o;` est une erreur, et c'est `match` qu'il
faut.

### Les variables du premier niveau

Une fonction du fichier principal peut lire une variable déclarée directement au
premier niveau (pas dans un bloc), et la modifier si c'est un `var` :

```bq
var total = 0;

fn ajouter(n: Int) {
    total += n;
}

ajouter(2);
print(total);   // 2
```

* Il n'y a qu'une variable, partagée par le premier niveau, toutes les fonctions
  et toutes les tâches.
* Un paramètre ou une variable locale du même nom la cache.
* Elle doit d'abord recevoir sa valeur. Un appel écrit avant la déclaration (ou
  dans sa valeur de départ) est une erreur de compilation si la fonction utilise
  la variable, directement ou non.
* Les fonctions d'un module importé ne la voient pas.
* Dans `grille[0][0] = f();`, `f` s'exécute avant la copie de `grille[0]` : les
  changements qu'elle fait à `grille` sont gardés.

### Les constantes

`const NOM [: Type] = expr;` nomme une valeur calculée par le compilateur :

```bq
const JOUR: Int = 24 * 60;
const SEMAINE = 7 * JOUR;
const TITRE = "BRI" + "QUE";
```

* L'expression utilise des valeurs écrites, d'autres constantes, des opérateurs et
  des parenthèses ; ni variables ni appels. Son type est `Int`, `Float`, `Bool` ou
  `String`.
* Ce qui échouerait à l'exécution échoue à la compilation : dépassement, division
  par zéro. Un texte constant fait au plus 64 Kio.
* Au premier niveau, une constante est visible dans tout son module, même avant sa
  déclaration, et `pub const` l'exporte. Les constantes ne peuvent pas dépendre
  les unes des autres en cercle. Dans un bloc, elle suit les règles de `let`.
* On ne peut ni l'affecter, ni l'utiliser comme motif de `match`.
* Le nom est libre ; l'usage est `EN_MAJUSCULES`.

## L'affectation

`x = expr;` donne une nouvelle valeur à un `var`, exactement du même type.
`x += e`, `-=`, `*=`, `/=` et `%=` veulent dire `x = x op e` (`s += "b"` marche
donc pour un texte). Affecter un `let` ou un nom non déclaré est une erreur de
compilation. C'est une instruction, pas une expression : `a = b = 1` est refusé.

## Les fonctions

```bq
fn ajouter(a: Int, b: Int) -> Int {
    return a + b;
}

fn saluer(nom: String) {      // sans `->` : renvoie Unit
    print("Bonjour, " + nom);
}
```

* Une fonction nommée se déclare **au premier niveau** seulement (une
  [fermeture](#les-fermetures) s'écrit partout), et peut être appelée avant sa
  déclaration.
* Un paramètre a un type et n'est pas modifiable. Au plus 255 paramètres, jamais
  de type `Unit`.
* `-> Type` donne le type de retour. `return expr;` doit avoir exactement ce type.
  `return;` n'est permis que dans une fonction `Unit`, qui peut aussi finir à sa
  `}`.
* Une fonction qui renvoie une valeur doit faire `return` sur **tous les
  chemins** ; sinon c'est une erreur de compilation. L'analyse est prudente :
  `if`/`else` dont les deux côtés renvoient, et une `loop` sans `break`,
  comptent ; une boucle `while` jamais, même `while true`.
* Une fonction voit ses paramètres, ses variables, les autres fonctions et les
  [variables du premier niveau](#les-variables-du-premier-niveau) du fichier
  principal.
* Les arguments sont calculés de gauche à droite et transmis par valeur. Un appel
  qui renvoie `Unit` est une instruction. Un autre résultat peut être ignoré :
  `f(1);`.
* Une fonction ne peut pas s'appeler `print`, et deux fonctions ne peuvent pas
  avoir le même nom : pas de surcharge.
* La récursion est permise. Au-delà de 10 000 appels imbriqués, c'est une erreur à
  l'exécution, réglable avec `brique run --max-depth N`.
* `return` au premier niveau est une erreur de compilation.

### Les fermetures

```bq
let double = |x: Int| x * 2;
print(double(21));                      // 42

fn ajouteur(n: Int) -> fn(Int) -> Int { // renvoie une fonction
    return |x| x + n;
}
print(ajouteur(5)(1));                  // 6

let signe = |n: Int| -> String {
    if n < 0 {
        return "négatif";
    }
    return "positif";
};
print(map([-1, 1], signe));             // ["négatif", "positif"]
```

* `|a, b| expression` ou `|a, b| { instructions }` ; `||` quand il n'y a pas de
  paramètre. Une `{` juste après les paramètres ouvre **toujours un bloc**, qui
  donne son résultat avec `return` ; un dictionnaire ou un ensemble demande des
  parenthèses : `|n| ({n})`.
* Le type est `fn(A, B) -> R` ; sans `->`, la fonction renvoie `Unit`. Les types
  doivent être égaux : une `fn(Cercle) -> Int` n'est pas une `fn(Forme) -> Int`.
* Un paramètre a besoin d'un type (`|x: Int|`), sauf si le contexte le donne :
  variable, paramètre, champ ou élément d'un type de fonction, ou appel d'une
  fonction générique. Les fermetures sont vérifiées après les autres arguments :
  `deux_fois(3, |x| x + 1)` marche avec
  `fn deux_fois<T>(x: T, f: fn(T) -> T)`.
* Le type de retour vient de l'expression, du contexte, de `-> Type` devant un
  bloc, ou du premier `return` du bloc. `?` ne le donne pas : un bloc qui utilise
  `?` avant son premier `return` a besoin de `-> Type`.
* **Les variables locales autour d'une fermeture sont copiées** à sa création,
  seulement celles qu'elle utilise. Elles n'y sont pas modifiables, et les
  changements faits ensuite dehors ne l'atteignent pas. Les
  [variables du premier niveau](#les-variables-du-premier-niveau), elles, sont
  partagées, comme dans une fonction nommée.
* Une fermeture n'a pas de nom à elle : elle ne peut pas s'appeler elle-même.
  Utilisez une fonction nommée.
* Une **fonction nommée** peut servir de valeur : `map(xs, double)`,
  `outils::double`. Les fonctions génériques, `async` et intégrées, non :
  appelez-les dans une fermeture.
* Toute expression peut être appelée : `f(x)`, `fs[0](x)`, `ajouteur(1)(2)`. La
  fonction rangée dans un champ demande des parenthèses, car `p.f(x)` appelle une
  méthode : `(p.f)(x)`. Une variable d'un type de fonction passe avant une
  fonction du même nom.
* `print` affiche `<fn>`. Les fonctions ne se comparent pas avec `==`, et ne sont
  ni clés ni constantes. À l'intérieur d'autres valeurs, deux d'entre elles sont
  égales quand elles viennent du même endroit du source avec les mêmes copies.
* Une fermeture peut faire `await`, mais ne peut ni prendre, ni copier, ni
  renvoyer une tâche.
* Au plus 254 paramètres et 255 variables copiées. Dans les erreurs à
  l'exécution, la fonction s'appelle `closure`.

| Appel | Résultat |
|---|---|
| `map(xs, f)` | la liste des `f(x)` de chaque élément |
| `filter(xs, f)` | les éléments pour lesquels `f(x)` est vrai |
| `fold(xs, depart, f)` | `depart` combiné à chaque élément : `total = f(total, x)` |
| `any(xs, f)` | `f(x)` est-il vrai pour un élément ? s'arrête au premier ; `false` si la liste est vide |
| `all(xs, f)` | `f(x)` est-il vrai pour tous ? s'arrête au premier faux ; `true` si la liste est vide |

Elles travaillent sur les listes, et une fonction à vous qui porte un de ces noms
passe avant. Il n'y a pas encore de tri avec une fonction.

## Les expressions

| Opérateurs | Opérandes | Résultat |
|---|---|---|
| `+` | `Int`,`Int` | `Int` |
| `+` | `Float`,`Float` | `Float` |
| `+` | `String`,`String` | `String` (mis bout à bout) |
| `- * / %` | `Int`,`Int` | `Int` |
| `- * / %` | `Float`,`Float` | `Float` |
| `< <= > >=` | `Int`,`Int` ou `Float`,`Float` | `Bool` |
| `== !=` | deux types égaux (sauf `Unit` et les fonctions) | `Bool` |
| `xs[i]` | `List<T>`, `Int` | `T` |
| `t.N` | tuple | type du membre `N` |
| `p.nom` | structure | type du champ |
| `&& \|\|` | `Bool`,`Bool` | `Bool` ; le second n'est calculé que s'il le faut |
| `-` devant une valeur | `Int` ou `Float` | même type |
| `!` | `Bool` | `Bool` |

Le calcul se fait de gauche à droite. Les priorités sont dans la
[grammaire](../specification/grammar.ebnf).

## Les instructions

* `if cond { ... } [else if cond { ... }]* [else { ... }]` : `cond` est un
  `Bool`.
* `while cond { ... }` : recommence tant que `cond` est vrai.
* `loop { ... }` : recommence jusqu'à un `break`.
* `for x in xs { ... }` : une fois par élément de la liste ;
  `for i in a..b { ... }` : une fois par `Int` avec `a <= i < b` (aucune quand
  `a >= b`). `x` et `i` sont neufs et non modifiables à chaque tour. La liste ou
  les bornes sont calculées une fois : ajouter à la liste pendant la boucle
  n'allonge pas la boucle.
* `break;` sort de la boucle la plus proche, `continue;` passe au tour suivant.
  Hors d'une boucle, c'est une erreur de compilation. Pas encore d'étiquettes.
* `{ ... }` : un bloc seul, qui limite la portée des noms.
* `return;` et `return expr;` : voir [Les fonctions](#les-fonctions).
* `print(expr);` : écrit la valeur et passe à la ligne. Un seul argument, de tout
  type sauf `Unit`. C'est une instruction, pas une valeur.
* `assert(cond);` et `assert(cond, "message");` : si `cond` est faux, le programme
  s'arrête avec l'erreur `assertion failed`, et la ligne. Le message est un texte
  écrit tel quel.
* `push(xs, v);` : voir [Listes et tuples](#listes-et-tuples).
* Une expression suivie de `;` : sa valeur est ignorée.

## Les textes

Échappements : `\n \t \r \0 \\ \"`. `+` met bout à bout, `==` et `!=` comparent le
contenu.

### Les textes sur plusieurs lignes

Entre `"`, un texte tient sur une ligne. Entre `"""`, il en a plusieurs :

```
let page = """
    <h1 class="titre">{titre}</h1>
      <p>Bonjour</p>
    """;
```

* Le texte commence à la ligne qui suit le premier `"""`, et le dernier est seul au
  début de la sienne. Les fins de ligne qui les touchent ne font pas partie du texte.
* Les espaces placés avant le dernier `"""` sont retirés de chaque ligne : ici, la
  première commence par `<h1`, et la deuxième par deux espaces. Une ligne qui en a
  moins est une erreur, sauf si elle est vide. `brique fmt` déplace tout le texte
  avec le code.
* `"` s'écrit tel quel ; les autres échappements et `{..}` marchent comme ailleurs.

### L'interpolation

`{expression}` dans un texte est remplacé par la valeur de l'expression, écrite
comme par `print`. `{{` et `}}` donnent une accolade.

```
let nom = "Anne";
let n = 2;
print("Bonjour {nom} : {n} + 1 = {n + 1}");   // Bonjour Anne : 2 + 1 = 3
print("{{n}} vaut {n}");                      // {n} vaut 2
```

* N'importe quelle expression qui a une valeur convient, même avec ses propres
  textes (`"{m["cle"]}"`), jusqu'à 16 niveaux. Le calcul va de gauche à droite.
* Un `{}` vide, une `}` seule ou une `{` non fermée est une erreur de compilation.
  Une valeur `Unit` ne s'interpole pas.
* Les motifs de `match` et le message d'`assert` sont des textes simples.

### Fonctions sur les textes

Toutes comptent en caractères Unicode, pas en octets. Un texte ne se modifie
pas : chaque fonction en renvoie un nouveau.

| Appel | Résultat |
|---|---|
| `len(s)` | nombre de caractères (`Int`) |
| `contains(s, partie)` | `Bool` |
| `starts_with(s, p)`, `ends_with(s, p)` | `Bool` |
| `find(s, partie)` | position de la première occurrence, `-1` s'il n'y en a pas (`0` pour une partie vide) |
| `substr(s, debut, nombre)` | `nombre` caractères à partir de `debut` ; hors du texte, erreur à l'exécution |
| `to_upper(s)`, `to_lower(s)`, `trim(s)` | `String` (`trim` enlève les espaces aux deux bouts) |
| `replace(s, de, vers)` | remplace chaque `de`, de gauche à droite ; un `de` vide ne change rien |
| `split(s, sep)` | `List<String>` ; un `sep` vide coupe en caractères ; deux séparateurs de suite donnent un texte vide |
| `join(parties, sep)` | `String` à partir d'une `List<String>` |
| `to_string(x)` | texte d'un `Int`, d'un `Float` ou d'un `Bool` |
| `parse_int(s)` | `Result<Int, String>` : `Ok` si `s` est un entier décimal qui entre, sinon `Err("cannot parse \"...\" as Int")` |
| `is_int(s)` | `Bool` : `parse_int(s)` serait-il `Ok` ? |

`len` et `contains` sont intégrées, comme pour les listes. Pour les autres noms,
une fonction à vous passe avant. Un résultat trop long donne l'erreur
`string exceeds the limit`.

## Les limites

Les blocs, boucles, fonctions, parenthèses et suites d'opérateurs s'imbriquent sur
256 niveaux au plus. À l'exécution : 1 000 000 000 d'instructions
(`--max-steps N`), 10 000 appels imbriqués (`--max-depth N`), 16 Mio par texte et
10 000 000 d'éléments par liste. Une
expression qui demande plus de 1024 places, ou une fonction de plus de 65 536
variables, est refusée à la compilation. Une boucle sans fin se termine donc par
une erreur au lieu de tourner toujours.

### Le plafond de mémoire

Un programme qui demande plus de 2048 Mio s'arrête avec `runtime error: out of
memory`, dans la VM, en code compilé et dans les exécutables. Ce qu'il avait
affiché reste affiché, et `attempt` ne peut pas rattraper cette erreur.

* `brique run --max-memory 500` change la limite (en Mio) ; `0` la retire.
  `brique test` accepte la même option.
* La variable d'environnement `BRIQUE_MAX_MEMORY` fait de même, et c'est le
  moyen de le faire pour un exécutable produit par `brique build`.
* La mémoire que prend du code C (SQLite, `extern fn`) et les piles des tâches
  ne sont pas comptées. La limite est vérifiée à quelques dizaines de Kio près.

## Les erreurs et les codes de sortie

Une erreur de compilation donne le fichier, la ligne, la colonne et un extrait, et
le compilateur en signale autant qu'il peut à la fois. Les codes de sortie sont
dans la [présentation](../../README.fr.md#les-commandes).
