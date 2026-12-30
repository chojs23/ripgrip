# Redis

## Exploration des clés

Double-cliquez sur une base de données dans l’explorateur pour afficher ses clés. ripgrip regroupe les clés d’après les deux-points de leur nom. La
clé `user:ada` se trouve donc dans le dossier `user`. Vous pouvez filtrer les clés par type et avec un motif tel que `user:*`.

![Les clés qui commencent par user et les champs de l’une d’elles](redis)

ripgrip lit les clés par petites étapes avec `SCAN` afin de ne pas bloquer le serveur.

## Modification des clés

Avec les boutons au-dessus de la liste, vous pouvez créer une clé, modifier son expiration ou la supprimer. Pour renommer ou copier une clé, faites un
clic droit dessus. Saisissez l’expiration au format `90s`, `15m`, `2h` ou `7d`.

Vous pouvez modifier les champs d’un hash, les membres d’un set et les entrées d’une liste [comme les lignes d’une table](editing).

: Vous ne pouvez pas modifier les chaînes de plus de 1 MiB. Dans un stream, vous pouvez ajouter et supprimer des entrées, mais pas les modifier.

## Streams et canaux

Pour un stream, ripgrip affiche aussi les groupes de consommateurs. Vous pouvez créer des groupes, modifier leur position, et acquitter des entrées en
attente ou les transférer à un autre consommateur.

Pour écouter des canaux et envoyer des messages, faites un clic droit sur la source de données et choisissez **Afficher les canaux**.

## Analyse de la mémoire
where: Clic droit sur une base de données > Analyser la mémoire

Cette commande répertorie les clés les plus grandes et affiche la mémoire occupée par motif de nom, par type et par expiration. Sur l’image, la clé
`jobs` occupe 70 % de la mémoire.

![La mémoire par motif de nom](redis-memory)

: Le résultat est une estimation fondée sur 100 000 clés au maximum. Cliquez sur **Lire toutes les clés** pour inclure les clés restantes.
