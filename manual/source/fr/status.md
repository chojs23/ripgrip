# État du serveur
Ce que fait le serveur en ce moment, qui est connecté et qui attend qui.

## Vue d’ensemble
where: Clic droit sur une source de données > Afficher l’état

Les nombres et la liste en dessous se rechargent toutes les 5 secondes. Le bouton avec le chronomètre désactive ce rechargement.

![L’état d’un serveur PostgreSQL](status)

| Base de données | Ce qui s’affiche |
| --- | --- |
| PostgreSQL, MySQL et apparentés, SQL Server | Sessions, verrous, instructions les plus lourdes |
| Redis | Mémoire, clients, commandes lentes |
| MongoDB | Opérations en cours |
| SQLite | Taille et réglages du fichier |
| DynamoDB | Tables, index et leur capacité |

## Arrêter une requête

Sélectionnez une session. Le premier bouton à droite arrête sa requête, le second ferme toute la connexion. ripgrip montre à qui est la session et
demande d’abord.

: Pas sur une source de données en lecture seule. SQL Server ne permet que de fermer la connexion.

## Verrous

Chaque ligne est une session qui attend, ou que d’autres attendent. Sur l’image, la deuxième session attend la
première, et la troisième attend la deuxième. C’est donc la première qu’il faut regarder.

![Qui attend qui](locks)
