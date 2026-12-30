# État du serveur

## Vue d’ensemble
where: Clic droit sur une source de données > Afficher l’état

Vous pouvez consulter l’activité et l’utilisation d’un serveur. Les informations affichées dépendent de la base de données.

![L’état d’un serveur PostgreSQL](status)

| Base de données | Contenu |
| --- | --- |
| PostgreSQL, CockroachDB, Redshift, MySQL, MariaDB, SQL Server | Sessions, verrous, instructions les plus lourdes |
| Redis | Mémoire, clients, commandes lentes |
| MongoDB | Opérations en cours |
| SQLite | Taille du fichier et réglages |
| DynamoDB | Tables, index et capacité |

L’état est actualisé toutes les 5 secondes. Pour désactiver l’actualisation automatique, cliquez sur le bouton en forme de chronomètre.

## Arrêter une requête ou une session

Vous pouvez arrêter une requête en cours ou fermer la connexion d’une session. Sélectionnez la session, puis cliquez sur l’un des boutons à droite. Le premier arrête la requête, le second ferme la connexion. Une boîte de dialogue de confirmation affiche d’abord des informations sur la session.

: Ces commandes ne sont pas disponibles pour les sources de données en lecture seule. Avec SQL Server, vous pouvez uniquement fermer la connexion.

## Verrous

Vous pouvez vérifier si des sessions en attendent d’autres. La liste contient les sessions qui attendent un verrou et celles qui le détiennent.

![Les sessions en attente et celles qui les bloquent](locks)

Dans cet exemple, la deuxième session attend la première, et la troisième attend la deuxième.
