# La bibliothèque standard

Tout est disponible sans rien importer. Une fonction de votre programme qui porte le même nom l'emporte.

`--allow-fs`, `--allow-net`, `--allow-env` et `--allow-run` autorisent ce qui touche au système.

## Core

| Fonction | Rôle |
|---|---|
| `print(value)` | Écrit une valeur et un saut de ligne. |
| `assert(condition: Bool)`<br>`assert(condition: Bool, "message")` | Arrête le programme si la condition est fausse. |
| `len(value) -> Int` | Nombre d'éléments d'une liste, map ou set, ou de caractères d'un texte. |
| `to_string(value) -> String` | Le texte d'un `Int`, d'un `Float` ou d'un `Bool`. |
| `parse_int(text: String) -> Result<Int, String>` | Lit un entier décimal. |
| `is_int(text: String) -> Bool` | `parse_int` réussirait-elle ? |
| `to_int(value) -> Int` | Convertit un nombre, ou donne le code d'un caractère. Un nombre qui ne tient pas est une erreur à l'exécution. |
| `to_float(value) -> Float` | Convertit un nombre. |
| `to_float32(value) -> Float32` | Convertit un nombre. |
| `to_float64(value) -> Float` | Convertit un nombre. |
| `to_int8(value) -> Int8` | Convertit un nombre. |
| `to_int16(value) -> Int16` | Convertit un nombre. |
| `to_int32(value) -> Int32` | Convertit un nombre. |
| `to_int64(value) -> Int` | Convertit un nombre. |
| `to_uint(value) -> UInt` | Convertit un nombre. |
| `to_uint8(value) -> UInt8` | Convertit un nombre. |
| `to_uint16(value) -> UInt16` | Convertit un nombre. |
| `to_uint32(value) -> UInt32` | Convertit un nombre. |
| `to_uint64(value) -> UInt` | Convertit un nombre. |
| `to_byte(value) -> UInt8` | Convertit un nombre. |
| `to_char(code: Int) -> Char` | Le caractère de ce code, ou une erreur à l'exécution. |
| `Ok(value: T) -> Result<T, E>` | Une réussite. |
| `Err(error: E) -> Result<T, E>` | Un échec. |
| `Some(value: T) -> Option<T>` | Une valeur qui est là. |
| `None` | L'absence de valeur. |
| `attempt(f: fn() -> T) -> Result<T, String>` | Appelle `f`. Une erreur à l'exécution donne un `Err` au lieu d'arrêter le programme. |
| `is_ok(result: Result<T, E>) -> Bool` | Est-ce `Ok` ? |
| `is_err(result: Result<T, E>) -> Bool` | Est-ce `Err` ? |
| `is_some(option: Option<T>) -> Bool` | Est-ce `Some` ? |
| `is_none(option: Option<T>) -> Bool` | Est-ce `None` ? |
| `unwrap(result: Result<T, E>) -> T`<br>`unwrap(option: Option<T>) -> T` | La valeur à l'intérieur ; une erreur à l'exécution s'il n'y en a pas. |
| `unwrap_or(result: Result<T, E>, other: T) -> T`<br>`unwrap_or(option: Option<T>, other: T) -> T` | La valeur à l'intérieur, ou `other` s'il n'y en a pas. |

## Collections

| Fonction | Rôle |
|---|---|
| `push(list: List<T>, value: T)` | Ajoute une valeur à une liste `var`. |
| `insert(set: Set<T>, value: T)` | Ajoute une valeur à un set `var`. |
| `remove(map: Map<K, V>, key: K)`<br>`remove(set: Set<T>, value: T)` | Retire une clé ou un élément, s'il est là. |
| `contains(collection, value) -> Bool`<br>`contains(text: String, part: String) -> Bool` | L'élément, la clé ou le texte est-il là ? |
| `keys(map: Map<K, V>) -> List<K>` | Les clés, dans l'ordre. |
| `values(map: Map<K, V>) -> List<V>` | Les valeurs, dans l'ordre des clés. |
| `map(list: List<T>, f: fn(T) -> U) -> List<U>` | Les résultats de `f` pour chaque élément. |
| `filter(list: List<T>, f: fn(T) -> Bool) -> List<T>` | Les éléments pour lesquels `f` est vraie. |
| `fold(list: List<T>, start: A, f: fn(A, T) -> A) -> A` | Combine `start` avec chaque élément, l'un après l'autre (la réduction). |
| `any(list: List<T>, f: fn(T) -> Bool) -> Bool` | `f` est-elle vraie pour un élément ? S'arrête au premier. |
| `all(list: List<T>, f: fn(T) -> Bool) -> Bool` | `f` est-elle vraie pour tous ? S'arrête au premier qui ne l'est pas. |
| `count(list: List<T>, f: fn(T) -> Bool) -> Int` | Combien d'éléments rendent `f` vraie. |
| `position(list: List<T>, f: fn(T) -> Bool) -> Option<Int>` | L'indice du premier élément qui rend `f` vraie. |
| `first_where(list: List<T>, f: fn(T) -> Bool) -> Option<T>` | Le premier élément qui rend `f` vraie. |
| `sort(list: List<T>) -> List<T>` | Une copie triée d'une liste de nombres, textes, caractères ou booléens. |
| `sort_by(list: List<T>, key: fn(T) -> K) -> List<T>` | Une copie triée selon la clé de chaque élément ; à clés égales, l'ordre reste. |
| `reverse(list: List<T>) -> List<T>` | Une copie à l'envers. |
| `unique(list: List<T>) -> List<T>` | Une copie sans répétitions ; la première de chaque valeur reste. |
| `flatten(lists: List<List<T>>) -> List<T>` | Les éléments de toutes les listes, à la suite. |
| `zip(first: List<T>, second: List<U>) -> List<(T, U)>` | Des paires d'éléments, autant que la liste la plus courte en a. |
| `sum(list: List<Int>) -> Int`<br>`sum(list: List<Float>) -> Float` | Le total ; 0 si la liste est vide. |
| `range(start: Int, end: Int) -> List<Int>` | Les entiers de `start` jusqu'à `end`, non compris. |
| `slice(list: List<T>, start: Int, count: Int) -> List<T>` | `count` éléments à partir de `start`. |
| `iter(list: List<T>) -> Iter<T>` | Les éléments d’une liste, un par un, à la demande. |
| `iter_from(start: Int) -> Iter<Int>` | `start`, `start + 1` et ainsi de suite, sans fin. |
| `iter_repeat(first: T, then: fn(T) -> T) -> Iter<T>` | `first`, puis ce que la fonction donne à partir de la valeur précédente, sans fin. |
| `iter_map(values: Iter<T>, change: fn(T) -> U) -> Iter<U>` | Chaque valeur transformée, seulement quand on la demande. |
| `iter_filter(values: Iter<T>, keep: fn(T) -> Bool) -> Iter<T>` | Les valeurs pour lesquelles la fonction est vraie. |
| `iter_take(values: Iter<T>, count: Int) -> Iter<T>` | Au plus `count` valeurs. |
| `iter_take_while(values: Iter<T>, holds: fn(T) -> Bool) -> Iter<T>` | Les valeurs jusqu’à la première pour laquelle la fonction est fausse. |
| `iter_skip(values: Iter<T>, count: Int) -> Iter<T>` | Tout sauf les `count` premières valeurs. |
| `iter_next(values: Iter<T>) -> Option<(T, Iter<T>)>` | La première valeur et la suite, ou `None`. |
| `iter_list(values: Iter<T>) -> List<T>` | Toutes les valeurs dans une liste ; coupez d’abord une séquence sans fin. |

## Mathématiques

| Fonction | Rôle |
|---|---|
| `PI: Float` | La constante du cercle. |
| `E: Float` | La base du logarithme naturel. |
| `INT_MIN: Int` | Le plus petit Int. |
| `INT_MAX: Int` | Le plus grand Int. |
| `abs(x: Int) -> Int`<br>`abs(x: Float) -> Float` | Le nombre sans son signe. |
| `min(a, b)`<br>`min(list)` | Le plus petit de deux nombres, ou d'une liste de nombres. |
| `max(a, b)`<br>`max(list)` | Le plus grand de deux nombres, ou d'une liste de nombres. |
| `sqrt(x: Float) -> Float` | Racine carrée. |
| `pow(x: Float, y: Float) -> Float` | `x` à la puissance `y`. |
| `floor(x: Float) -> Float` | Arrondit vers le bas. |
| `ceil(x: Float) -> Float` | Arrondit vers le haut. |
| `round(x: Float) -> Float` | Arrondit à l'entier le plus proche ; les moitiés s'éloignent de zéro. |
| `sin(x: Float) -> Float` | Sinus, en radians. |
| `cos(x: Float) -> Float` | Cosinus, en radians. |
| `tan(x: Float) -> Float` | Tangente, en radians. |
| `asin(x: Float) -> Float` | Angle, en radians, dont le sinus est `x`. |
| `acos(x: Float) -> Float` | Angle, en radians, dont le cosinus est `x`. |
| `atan(x: Float) -> Float` | Angle, en radians, dont la tangente est `x`. |
| `atan2(y: Float, x: Float) -> Float` | Angle du point `(x, y)`, en radians. |
| `ln(x: Float) -> Float` | Logarithme naturel. |
| `log10(x: Float) -> Float` | Logarithme de base 10. |
| `log2(x: Float) -> Float` | Logarithme de base 2. |
| `exp(x: Float) -> Float` | e à la puissance `x`. |
| `random() -> Float` | Un nombre de 0 à 1, 1 exclu. Pas pour les secrets. |
| `random_int(start: Int, end: Int) -> Int` | Un entier de `start` à `end`, `end` exclu. |

## Texte

| Fonction | Rôle |
|---|---|
| `chars(text: String) -> List<Char>` | Les caractères d'un texte. |
| `from_chars(list: List<Char>) -> String` | Le texte fait de ces caractères. |
| `bytes(text: String) -> List<UInt8>` | Les octets UTF-8 d'un texte. |
| `starts_with(text: String, start: String) -> Bool` | Le texte commence-t-il par `start` ? |
| `ends_with(text: String, end: String) -> Bool` | Le texte finit-il par `end` ? |
| `find(text: String, part: String) -> Int` | Position de la première occurrence, ou -1. |
| `substr(text: String, start: Int, count: Int) -> String` | `count` caractères à partir de `start`. |
| `to_upper(text: String) -> String` | En majuscules. |
| `to_lower(text: String) -> String` | En minuscules. |
| `trim(text: String) -> String` | Sans les espaces aux deux bouts. |
| `replace(text: String, from: String, to: String) -> String` | Remplace chaque `from`. |
| `split(text: String, separator: String) -> List<String>` | Les parties entre les séparateurs. |
| `join(parts: List<String>, separator: String) -> String` | Les parties avec un séparateur entre elles. |
| `fixed(x: Float, decimals: Int) -> String` | Le nombre avec ce nombre de décimales, de 0 à 17 ; une moitié exacte va vers le chiffre pair : `fixed(2.5, 0)` donne `2`. |
| `pad_left(text: String, width: Int, fill: String) -> String` | Ajoute `fill`, un caractère, avant le texte jusqu'à `width` caractères. |
| `pad_right(text: String, width: Int, fill: String) -> String` | Ajoute `fill`, un caractère, après le texte jusqu'à `width` caractères. |
| `repeat(text: String, times: Int) -> String` | Le texte, ce nombre de fois. |
| `sha256(text: String) -> String` | Le SHA-256 d'un texte, en hexadécimal. Pas pour les mots de passe : voir `password_hash`. |
| `totp_code(secret: String, time: Int) -> Result<String, String>` | Les six chiffres qu'affiche une application d'authentification à cet instant (comme `now()`), pour une clé en base 32 (RFC 6238). |

## Entrées et sorties

| Fonction | Rôle |
|---|---|
| `read_line() -> Result<String, String>` | Une ligne de l'entrée standard. |

## Fichiers

| Fonction | Rôle |
|---|---|
| `read_file(path: String) -> Result<String, String>` | Le texte d'un fichier. Demande `--allow-fs`. |
| `write_file(path: String, text: String) -> Result<Unit, String>` | Crée ou remplace un fichier. Demande `--allow-fs`. |
| `append_file(path: String, text: String) -> Result<Unit, String>` | Ajoute du texte à la fin d'un fichier. Demande `--allow-fs`. |
| `file_exists(path: String) -> Bool` | Y a-t-il un fichier à ce chemin ? Demande `--allow-fs`. |
| `list_dir(path: String) -> Result<List<String>, String>` | Les noms triés du contenu d'un dossier. Demande `--allow-fs`. |
| `create_dir(path: String) -> Result<Unit, String>` | Crée un dossier, et ceux au-dessus. Demande `--allow-fs`. |
| `remove_file(path: String) -> Result<Unit, String>` | Supprime un fichier. Demande `--allow-fs`. |
| `remove_dir(path: String) -> Result<Unit, String>` | Supprime un dossier vide. Demande `--allow-fs`. |
| `rename(from: String, to: String) -> Result<Unit, String>` | Renomme ou déplace un fichier ou un dossier. Demande `--allow-fs`. |
| `copy_file(from: String, to: String) -> Result<Unit, String>` | Copie un fichier. Demande `--allow-fs`. |
| `is_dir(path: String) -> Bool` | Y a-t-il un dossier à ce chemin ? Demande `--allow-fs`. |
| `file_size(path: String) -> Result<Int, String>` | La taille d'un fichier en octets. Demande `--allow-fs`. |
| `path_join(folder: String, name: String) -> String` | Un chemin à l'intérieur d'un dossier. |
| `path_name(path: String) -> String` | La dernière partie d'un chemin. |
| `path_parent(path: String) -> String` | Un chemin sans sa dernière partie. |
| `path_extension(path: String) -> String` | Ce qui suit le dernier point du nom, ou `""`. |
| `image_clean(from: String, to: String) -> Result<(String, Int, Int), String>` | Copie une image JPEG, PNG, GIF ou WebP sans ce qui y est caché, comme le lieu d'une photo. Donne sa nature, sa largeur et sa hauteur. Demande `--allow-fs`. |
| `image_resize(from: String, to: String, largest: Int) -> Result<(String, Int, Int), String>` | Comme `image_clean`, et la copie a au plus `largest` points de côté. Donne la nature et les dimensions de la copie. Demande `--allow-fs`. |

## Réseau

| Fonction | Rôle |
|---|---|
| `tcp_connect(host: String, port: Int) -> Result<Connection, String>` | Se connecte à un programme qui écoute. Demande `--allow-net`. |
| `tcp_listen(host: String, port: Int) -> Result<Listener, String>` | Attend des connexions sur un port ; 0 en prend un libre. Demande `--allow-net`. |
| `tls_listen(host: String, port: Int, certificate: String, key: String) -> Result<Listener, String>` | Comme `tcp_listen`, pour un serveur `https` : le certificat et sa clé privée sont des textes PEM. Demande `--allow-net`. |
| `tcp_accept(listener: Listener) -> Result<Connection, String>` | Attend la connexion suivante. |
| `tcp_read(connection: Connection) -> Result<String, String>` | Le texte arrivé, dès qu'il y en a. |
| `tcp_read_line(connection: Connection) -> Result<String, String>` | La ligne suivante, sans sa fin. |
| `tcp_write(connection: Connection, text: String) -> Result<Unit, String>` | Envoie un texte. |
| `udp_open(host: String, port: Int) -> Result<UdpSocket, String>` | Une prise pour des messages UDP ; le port 0 en prend un libre. Demande `--allow-net`. |
| `udp_send(socket: UdpSocket, host: String, port: Int, text: String) -> Result<Unit, String>` | Envoie un message UDP. |
| `udp_receive(socket: UdpSocket) -> Result<(String, String, Int), String>` | Attend un message UDP : son texte, et l'hôte et le port d'où il vient. |
| `close(socket: Socket) -> Unit` | Ferme une `Connection`, un `Listener`, un `UdpSocket`, un `Sqlite`, un `Worker` ou un `Process`, qui est alors arrêté. |
| `local_port(socket: Socket) -> Int` | Le port utilisé de ce côté ; 0 une fois fermé. |
| `set_timeout(socket: Socket, milliseconds: Int) -> Unit` | Combien de temps attendre l'autre côté ; 0 est sans fin. C'est 30 secondes au départ. |
| `remote_address(connection: Connection) -> String` | L'adresse de l'autre bout, comme `203.0.113.7` ; `""` une fois fermé. |
| `http_get(url: String) -> Result<(Int, String), String>` | Le statut et le corps d'une page. Suit les redirections. Demande `--allow-net`. |
| `http_request(method: String, url: String, headers: Map<String, String>, body: String) -> Result<(Int, Map<String, String>, String), String>` | Envoie une demande HTTP : statut, en-têtes et corps de la réponse. Demande `--allow-net`. |
| `http_read(connection: Connection) -> Result<(String, String, String, Map<String, String>, String), String>` | Lit une demande HTTP : méthode, chemin, requête, en-têtes et corps. |
| `http_receive(connection: Connection, folder: String, largest: Int) -> Result<(String, String, String, Map<String, String>, String, List<(String, String, String, Int)>), String>` | Comme `http_read`, et les fichiers d'un formulaire vont dans `folder`. La dernière valeur les liste : champ, nom donné par le visiteur, chemin, taille. Demande `--allow-fs`. |
| `http_reply(connection: Connection, status: Int, headers: Map<String, String>, body: String) -> Result<Unit, String>` | Répond à une demande HTTP et ferme la connexion. |
| `http_send_file(connection: Connection, status: Int, headers: Map<String, String>, path: String) -> Result<Unit, String>` | Répond avec un fichier, comme une image, et ferme la connexion. Demande `--allow-fs`. |
| `url_parse(text: String) -> Result<(String, String, Int, String, String), String>` | Le schéma, l'hôte, le port, le chemin et la requête d'une URL. |
| `url_encode(text: String) -> String` | Un texte rendu sûr dans une URL : `"a b"` donne `"a%20b"`. |
| `url_decode(text: String) -> Result<String, String>` | L'inverse de `url_encode`. |
| `url_query(query: String) -> Map<String, String>` | Les valeurs d'une requête ou d'un formulaire, comme `a=1&b=2`. |

## Concurrence

`start_worker` lance une fonction sur un autre fil. Un travailleur a ses propres valeurs : pas de mémoire partagée ni de verrous, seuls des textes circulent. Sa fonction ne peut utiliser aucune variable globale (les constantes, oui) ni de fonction C. Le programme attend la fin de ses travailleurs, même après `exit` ; une attente de message s'arrête alors par une `Err`. Avec `brique test`, ce qu'ils affichent n'est pas comparé.

| Fonction | Rôle |
|---|---|
| `sleep(milliseconds: Int) -> Unit` | Attend. `await sleep(..)` laisse les autres tâches avancer. |
| `cancel(task: Task<T>) -> Bool` | Arrête une tâche : elle ne repart jamais. `false` si elle avait déjà fini. |
| `is_done(task: Task<T>) -> Bool` | La tâche a-t-elle un résultat ? |
| `is_cancelled(task: Task<T>) -> Bool` | La tâche a-t-elle été annulée ? |
| `yield_now()` | Laisse avancer les autres tâches prêtes. |
| `start_worker(work: fn(Worker) -> Unit) -> Result<Worker, String>` | Lance une fonction du programme sur son propre fil, avec ses propres valeurs. `work` est son nom ; elle reçoit son bout de la liaison. |
| `send_message(worker: Worker, text: String) -> Result<Unit, String>` | Envoie un texte à l’autre côté, sans attendre. |
| `receive_message(worker: Worker) -> Result<String, String>` | Attend le prochain texte de l’autre côté ; `Err` quand plus aucun ne peut venir. |
| `wait_worker(worker: Worker) -> Result<Unit, String>` | Annonce qu’il n’y a plus rien à envoyer et attend la fin du travailleur : `Err` s’il a échoué. |

## Système

| Fonction | Rôle |
|---|---|
| `args() -> List<String>` | Les arguments donnés au programme. |
| `env_var(name: String) -> Option<String>` | Une variable d'environnement. Demande `--allow-env`. |
| `run_command(program: String, arguments: List<String>) -> Result<(Int, String, String), String>` | Lance un programme et attend : son code de sortie, sa sortie et ses erreurs. Demande `--allow-run`. |
| `run_command_input(program: String, arguments: List<String>, input: String) -> Result<(Int, String, String), String>` | Comme `run_command`, en donnant ce texte à lire au programme. Demande `--allow-run`. |
| `start_command(program: String, arguments: List<String>) -> Result<Process, String>` | Lance un programme et continue sans l’attendre. Demande `--allow-run`. |
| `write_input(process: Process, text: String) -> Result<Unit, String>` | Donne ce texte à lire à un programme en marche. |
| `close_input(process: Process) -> Unit` | Indique à un programme en marche qu’il n’y a plus rien à lire. |
| `read_output(process: Process) -> Result<String, String>` | Attend la prochaine ligne écrite par un programme en marche ; `Err` quand il n’y en a plus. |
| `wait_command(process: Process) -> Result<(Int, String, String), String>` | Ferme l’entrée et attend la fin : le code de sortie, puis la sortie et les erreurs pas encore lues. |
| `kill_command(process: Process) -> Unit` | Arrête un programme en marche. |
| `is_running(process: Process) -> Bool` | Le programme tourne-t-il encore ? |
| `exit(code: Int) -> Unit` | Termine le programme avec ce code, de 0 à 255. |
| `os_name() -> String` | `"linux"`, `"macos"`, `"windows"`... |
| `now() -> Int` | La date et l'heure, en millisecondes depuis 1970. |
| `clock() -> Int` | Des millisecondes qui ne reculent jamais, pour mesurer une durée. |
| `format_date(time: Int) -> String` | Une date de `now()`, comme `2026-12-31T21:22:00Z` (temps universel). |
| `parse_date(text: String) -> Result<Int, String>` | L'inverse de `format_date` ; l'heure peut être omise. |
| `date_parts(time: Int) -> (Int, Int, Int, Int, Int, Int)` | Année, mois, jour, heure, minute et seconde, en temps universel. |
| `zone_offset(zone: String, time: Int) -> Result<Int, String>` | Millisecondes d’avance d’un fuseau tel que `Africa/Lubumbashi` sur le temps universel, à ce moment. |
| `local_zone() -> String` | Le fuseau horaire de cet ordinateur, ou `UTC` s’il est inconnu. |
| `format_date_in(time: Int, zone: String) -> Result<String, String>` | La date et l’heure affichées dans un fuseau, sous la forme `2027-01-02T08:26:00+02:00`. |

## Données : JSON, SQLite, secrets

| Fonction | Rôle |
|---|---|
| `json_parse(text: String) -> Result<Json, String>` | Lit un texte JSON, comme la réponse d'un service en ligne. |
| `json_text(value: Json) -> String` | Écrit du JSON sur une ligne. JSON n'a pas d'infini : un `Float` infini devient `null`. |
| `json_pretty(value: Json) -> String` | Écrit du JSON sur plusieurs lignes, pour les humains. |
| `json_get(value: Json, path: String) -> Result<Json, String>` | Ce qui est à un chemin : `"list.0.name"` est le `name` du premier élément de `list`. |
| `json_bool(value: Json, path: String) -> Result<Bool, String>` | Le `Bool` à un chemin. |
| `json_int(value: Json, path: String) -> Result<Int, String>` | L'`Int` à un chemin. |
| `json_float(value: Json, path: String) -> Result<Float, String>` | Le `Float` à un chemin ; un `Int` est converti. |
| `json_string(value: Json, path: String) -> Result<String, String>` | Le texte à un chemin. |
| `json_list(value: Json, path: String) -> Result<List<Json>, String>` | La liste à un chemin. |
| `sqlite_open(path: String) -> Result<Sqlite, String>` | Ouvre la base SQLite d'un fichier, ou la crée ; `:memory:` ne garde rien. Demande `--allow-fs`. |
| `sqlite_run(db: Sqlite, sql: String, values: List<Json>) -> Result<Int, String>` | Exécute une instruction SQL, et donne le nombre de lignes changées. Chaque `?` prend la valeur suivante. |
| `sqlite_query(db: Sqlite, sql: String, values: List<Json>) -> Result<List<Map<String, Json>>, String>` | Les lignes que donne une instruction SQL : `row["name"]` est une colonne. Chaque `?` prend la valeur suivante. |
| `password_hash(password: String) -> Result<String, String>` | Ce qu'il faut garder d'un mot de passe : on ne peut pas le retrouver. Lent exprès ; voir `await`. |
| `password_check(password: String, kept: String) -> Result<Bool, String>` | Est-ce le mot de passe pour lequel `password_hash` a donné `kept` ? |
| `secret_token() -> Result<String, String>` | 64 lettres et chiffres que personne ne peut deviner, pour une session ou une clé. |

