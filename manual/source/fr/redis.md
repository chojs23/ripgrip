# Redis
Les clés sous forme d’arbre, avec leurs valeurs à côté.

## Parcourir les clés

Double-cliquez sur une base de données dans l’explorateur. Les dossiers viennent des deux-points dans les noms : `user:ada` est dans `user`. Le champ du
haut accepte un motif comme `user:*`, et la liste à côté un type.

![Les clés qui commencent par user, et les champs de l’une d’elles](redis)

ripgrip lit les noms par petites étapes avec `SCAN`, sans bloquer le serveur.

## Modifier les clés

Les boutons au-dessus de la liste créent une clé, changent l’expiration ou suppriment des clés. Le menu contextuel permet aussi d’en renommer ou d’en
copier une. Une expiration s’écrit `90s`, `15m`, `2h` ou `7d`.

Les valeurs se modifient [comme des lignes](editing) : champs d’un hash, membres d’un set, entrées d’une liste.

: Les textes de plus de 1 MiB ne sont pas modifiables. Les entrées d’un stream peuvent être ajoutées et supprimées, mais pas modifiées.

## Streams et canaux

Un stream affiche la liste de ses groupes de consommateurs. Vous pouvez créer et déplacer des groupes, et acquitter des entrées en attente ou les
transférer à un autre consommateur.

**Afficher les canaux**, dans le menu de la source de données, permet d’écouter des canaux et d’y publier des messages.

## Ce qui occupe la mémoire
where: Clic droit sur une base de données > Analyser la mémoire

Les clés les plus grandes, et la mémoire par motif de nom, par type et par expiration. Sur l’image, une seule clé nommée `jobs` occupe 70 %.

![La mémoire par motif de nom](redis-memory)

: Les 100 000 premières clés sont mesurées, ce qui donne un bon échantillon. **Lire toutes les clés** mesure le reste.
