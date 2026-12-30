# Redis

## Exploration des clés

Double-cliquez sur une base de données dans l’explorateur pour afficher ses clés. Les clés sont regroupées d’après les deux-points contenus dans leur
nom. Par exemple, `user:ada` se trouve dans le dossier `user`. Vous pouvez filtrer les clés par type et avec un motif tel que `user:*`.

![Les clés qui commencent par user et les champs de l’une d’elles](redis)

ripgrip lit les clés par petites étapes avec `SCAN` afin de ne pas bloquer le serveur.

## Modification des clés

Les boutons au-dessus de la liste permettent de créer une clé, de modifier son expiration ou de la supprimer. Pour renommer ou copier une clé, faites
un clic droit dessus. Saisissez l’expiration au format `90s`, `15m`, `2h` ou `7d`.

Vous pouvez modifier les champs d’un hash, les membres d’un set et les entrées d’une liste [comme les lignes d’une table](editing).

: Les chaînes de plus de 1 MiB ne peuvent pas être modifiées. Les entrées d’un stream peuvent être ajoutées et supprimées, mais pas modifiées.

## Streams et canaux

Pour un stream, ripgrip affiche également les groupes de consommateurs. Vous pouvez créer des groupes, modifier leur position, et acquitter des
entrées en attente ou les transférer à un autre consommateur.

Pour écouter des canaux et envoyer des messages, faites un clic droit sur la source de données et choisissez **Afficher les canaux**.

## Analyse de la mémoire
where: Clic droit sur une base de données > Analyser la mémoire

Cette commande répertorie les clés les plus grandes et affiche la mémoire occupée par motif de nom, par type et par expiration. Sur l’image, la clé
`jobs` occupe 70 % de la mémoire.

![La mémoire par motif de nom](redis-memory)

: Le résultat est une estimation fondée sur 100 000 clés au maximum. Cliquez sur **Lire toutes les clés** pour inclure les clés restantes.
