# État du serveur

## Vue d’ensemble
where: Clic droit sur une source de données > Afficher l’état

L’état est actualisé toutes les 5 secondes. Cliquez sur le bouton en forme de chronomètre pour désactiver cette actualisation.

![L’état d’un serveur PostgreSQL](status)

| Base de données | Contenu |
| --- | --- |
| PostgreSQL, CockroachDB, Redshift, MySQL, MariaDB, SQL Server | Sessions, verrous, instructions les plus lourdes |
| Redis | Mémoire, clients, commandes lentes |
| MongoDB | Opérations en cours |
| SQLite | Taille et réglages du fichier |
| DynamoDB | Tables, index et capacité |

## Arrêt d’une requête ou d’une session

Sélectionnez la session. Le premier bouton à droite arrête la requête, le second ferme la connexion. ripgrip affiche la session et demande une
confirmation avant de l’arrêter.

: Cette fonction n’est pas disponible pour une source de données en lecture seule. Avec SQL Server, vous pouvez uniquement fermer la connexion.

## Verrous

La liste contient les sessions qui attendent un verrou et celles qui le détiennent. Sur l’image, la deuxième session attend la première, et la
troisième attend la deuxième.

![Les sessions en attente et celles qui les bloquent](locks)
