# La philosophie de BRIQUE

[English](../philosophy.md) · [Documentation en français](README.md)

BRIQUE veut se lire aussi facilement qu'un script et trouver les erreurs avant
que le programme tourne. Quand les deux s'opposent, voici ce qui tranche.

## Les erreurs doivent être trouvées tôt

Chaque valeur a un type, connu avant l'exécution. On l'écrit rarement à
l'intérieur d'une fonction, et toujours dans sa signature, là où le lecteur en a
besoin. Il n'y a pas de null : une valeur qui peut manquer est une `Option`, et
une opération qui peut échouer donne un `Result`. `match` doit couvrir tous les
cas.

## Rien ne se passe dans votre dos

Un nombre ne devient jamais un texte, et un `Int` ne devient jamais un `Float`,
sans que vous le demandiez. Un dépassement d'entier ou un mauvais index arrête
le programme avec un message au lieu de donner une réponse fausse. Un `let` ne
change pas ; ce qui change s'écrit `var`. Les listes, les dictionnaires et les
structures sont des valeurs : une fonction qui en reçoit une ne peut pas
modifier la vôtre.

## Un programme ne fait que ce que vous permettez

Lire un fichier, ouvrir une connexion, lire l'environnement ou lancer un autre
programme, ou appeler du code C, demandent chacun une permission, donnée par la personne qui exécute le
programme, pas par celle qui l'a écrit. Le bytecode est vérifié avant de tourner.

## Attendre et calculer sont deux choses

Les tâches `async` partagent un seul fil : elles attendent ensemble, dans un
ordre toujours le même. Calculer sur plusieurs cœurs est le travail des workers,
qui ne partagent aucune mémoire et s'envoient des textes. Il n'y a donc aucun
verrou à oublier.

## Tout est là dès le premier jour

Le formateur, les tests, le serveur de langage et le gestionnaire de paquets,
Stone, viennent avec le langage. Il y a un seul style, et rien à assembler avant
d'écrire son premier programme.

## Nous annonçons ce qui existe

Une fonctionnalité est documentée une fois écrite et testée. Ce qui manque est
noté comme manquant, dans le [rapport de conformité](../conformite.md).

## Ce que BRIQUE ne cherche pas à être

Le langage est jeune : il peut encore changer avant la 1.0. Il ne gère pas la
mémoire à la main et n'offre pas les garanties de Rust sur les emprunts. Pour la
boucle la plus serrée d'un gros calcul, un langage système reste plus rapide ;
voir les [temps mesurés](../../benchmarks/README.md).
