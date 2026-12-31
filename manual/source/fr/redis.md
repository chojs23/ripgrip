# Redis

## Parcourir les clés

Double-cliquez sur une base de données dans l’explorateur pour afficher ses clés. Les clés sont regroupées dans des dossiers d’après les deux-points contenus dans leur nom. Par exemple, `user:ada` s’affiche dans le dossier `user`. Vous pouvez filtrer les clés par type et avec un motif tel que `user:*`.

![Les clés qui commencent par user et les champs de l’une d’elles](redis)

Les clés sont lues avec la commande `SCAN`.

## Modifier des clés

Les boutons en dessous de la liste vous permettent d’ajouter et de supprimer des clés, et de modifier leur expiration. Saisissez l’expiration au format `90s`, `15m`, `2h` ou `7d`. Pour renommer ou copier une clé, faites un clic droit dessus.

Vous pouvez modifier les champs d’un hash, les membres d’un set et les entrées d’une liste de la même manière que les [lignes d’une table](editing).

: Les chaînes de plus de 1 MiB ne peuvent pas être modifiées. Les entrées d’un stream peuvent être ajoutées et supprimées, mais pas modifiées.

## Redis Cluster

Pour vous connecter à un Redis Cluster, saisissez l’adresse de l’un de ses serveurs. Les autres serveurs sont détectés automatiquement.

: Les commandes portant sur plusieurs clés, comme `DEL` et `MSET`, sont divisées si les clés se trouvent sur des serveurs différents. Elles ne sont alors pas atomiques.

## Streams et canaux

Lorsque vous ouvrez un stream, ses groupes de consommateurs s’affichent également. Vous pouvez créer des groupes de consommateurs et modifier leur position. Les entrées en attente peuvent être acquittées ou transférées à un autre consommateur.

Pour vous abonner à des canaux ou envoyer des messages, faites un clic droit sur la source de données et sélectionnez **Afficher les canaux**.

## Analyser la mémoire
where: Clic droit sur une base de données > Analyser la mémoire

Vous pouvez identifier les clés qui occupent le plus de mémoire. Les clés les plus grandes sont répertoriées, ainsi que la mémoire occupée par motif de nom, par type et par expiration.

![La mémoire par motif de nom](redis-memory)

: Le résultat est une estimation qui repose sur 100 000 clés au maximum. Pour inclure les clés restantes, cliquez sur **Lire toutes les clés**.
