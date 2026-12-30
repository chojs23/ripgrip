# Bases de données prises en charge

L’exploration, les requêtes, la modification des données, les graphiques et l’export sont disponibles pour toutes les bases de données prises en
charge. Le tableau indique les bases de données compatibles avec les autres fonctions. [MongoDB](mongodb), [Redis](redis) et [DynamoDB](dynamodb) sont
décrits sur des pages distinctes.

| | PostgreSQL | CockroachDB | Redshift | MySQL, MariaDB | SQLite | SQL Server |
| --- | --- | --- | --- | --- | --- | --- |
| [Annulation des modifications exécutées](safe-changes#undo) | oui | oui | | oui | oui | oui |
| [Plans mesurés](plans#measure) | oui | oui | | oui | | oui |
| [Débogueur](debugger) | oui | | | | | |
| [Modification des tables dans une boîte de dialogue](schemas) | oui | oui | partiellement | oui | oui | oui |
| [Diagrammes](diagrams) | oui | oui | oui | oui | oui | oui |
| [Comparaison de la structure](compare#structure) | oui | oui | | oui | oui | oui |
| [Dumps](import-export#dumps) | oui | oui | | oui | oui | oui |
| [Données de test](test-data) | oui | oui | | oui | oui | oui |
| [Recherche dans les données](search#in-data) | oui | oui | oui | oui | oui | oui |
| [Vérification de la base de données](check) | oui | oui | | oui | oui | oui |
| [Utilisateurs et droits](permissions) | oui | oui | | oui | | oui |
| [Verrous](status#locks) | oui | oui | oui | oui | | oui |
| [Sources jointes](data-sources#joined) | oui | oui | oui | oui | oui | oui |

## Versions testées

ripgrip est testé avec PostgreSQL 17, CockroachDB 25.4, MySQL 8.4, MariaDB 10.6 et 11.8, SQL Server 2022, MongoDB 8, Redis 5 à 8 et DynamoDB Local.

La prise en charge de Redshift repose sur la documentation de Redshift. Elle n’a pas encore été testée sur un véritable cluster.

## Authentification

Vous pouvez vous connecter avec un nom d’utilisateur et un mot de passe, ou avec un certificat si le serveur le permet. SSH est disponible pour toutes
les bases de données. L’authentification par Windows, Kerberos, Microsoft Entra ou IAM (pour RDS et Redshift) n’est pas prise en charge.
