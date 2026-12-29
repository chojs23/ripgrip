# Bases prises en charge
Ce qui fonctionne avec chaque base de données.

L’exploration, les requêtes, la modification, les graphiques et les exports fonctionnent partout. [MongoDB](mongodb), [Redis](redis) et
[DynamoDB](dynamodb) ont leur propre page. Pour les autres :

| | PostgreSQL | CockroachDB | Redshift | MySQL, MariaDB | SQLite | SQL Server |
| --- | --- | --- | --- | --- | --- | --- |
| [Annuler les modifications exécutées](safe-changes#undo) | oui | oui | | oui | oui | oui |
| [Plans mesurés](plans#measure) | oui | oui | | oui | | oui |
| [Débogueur](debugger) | oui | | | | | |
| [Modifier les tables dans une fenêtre](schemas) | oui | oui | en partie | oui | oui | oui |
| [Diagrammes](diagrams) | oui | oui | oui | oui | oui | oui |
| [Comparer la structure](compare#structure) | oui | oui | | oui | oui | oui |
| [Dumps](import-export#dumps) | oui | oui | | oui | oui | oui |
| [Données de test](test-data) | oui | oui | | oui | oui | oui |
| [Rechercher dans les données](search#in-data) | oui | oui | oui | oui | oui | oui |
| [Vérification d’une base](check) | oui | oui | | oui | oui | oui |
| [Utilisateurs et droits](permissions) | oui | oui | | oui | | oui |
| [Verrous](status#locks) | oui | oui | oui | oui | | oui |
| [Sources jointes](data-sources#joined) | oui | oui | oui | oui | oui | oui |

## Versions

ripgrip est testé avec PostgreSQL 17, CockroachDB 25.4, MySQL 8.4, MariaDB 10.6 et 11.8, SQL Server 2022, MongoDB 8, Redis 5 à 8 et DynamoDB Local.

## Redshift

La prise en charge de Redshift est écrite d’après sa documentation. Elle n’a pas encore été essayée sur un vrai cluster.

## Authentification

Toutes les bases acceptent un utilisateur et un mot de passe, un certificat si le serveur le permet, et SSH. Ne sont pas pris en charge :
l’authentification Windows et Kerberos, Microsoft Entra, et IAM pour RDS et Redshift.
