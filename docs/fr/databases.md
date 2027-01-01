# Bases de données prises en charge

Avec toutes les bases de données prises en charge, vous pouvez consulter et modifier des données, exécuter des requêtes, créer des graphiques et exporter des données. Les autres fonctions dépendent de la base de données, comme l’indique le tableau suivant. [MongoDB](mongodb), [Redis](redis) et [DynamoDB](dynamodb) sont décrits sur des pages distinctes.

| | PostgreSQL | CockroachDB | Redshift | MySQL, MariaDB | SQLite | DuckDB | ClickHouse | SQL Server | Oracle |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| [Annulation des modifications exécutées](safe-changes#undo) | oui | oui | | oui | oui | oui | | oui | oui |
| [Plans mesurés](plans#measure) | oui | oui | | oui | | oui | | oui | |
| [Débogueur](debugger) | oui | | | | | | | | |
| [Modification des tables dans une boîte de dialogue](schemas) | oui | oui | partiellement | oui | oui | oui | partiellement | oui | oui |
| [Diagrammes](diagrams) | oui | oui | oui | oui | oui | oui | oui | oui | oui |
| [Comparaison de la structure](compare#structure) | oui | oui | | oui | oui | oui | | oui | oui |
| [Fichiers SQL comme source de données](data-sources#sql-files) | oui | oui | en partie | oui | oui | oui | oui | oui | oui |
| [Dumps](import-export#dumps) | oui | oui | | oui | oui | oui | | oui | oui |
| [Données de test](test-data) | oui | oui | | oui | oui | oui | oui | oui | oui |
| [Recherche dans les données](search#in-data) | oui | oui | oui | oui | oui | oui | oui | oui | oui |
| [Vérification de la base de données](check) | oui | oui | | oui | oui | | | oui | oui |
| [Utilisateurs et droits](permissions) | oui | oui | | oui | | | | oui | |
| [Verrous](status#locks) | oui | oui | oui | oui | | | | oui | oui |
| [Sources jointes](data-sources#joined) | oui | oui | oui | oui | oui | oui | oui | oui | oui |

## Versions testées

ripgrip est testé avec PostgreSQL 17, CockroachDB 25.4, ClickHouse 24.8 à 26.12, MySQL 8.4, MariaDB 10.6 et 11.8, SQL Server 2022, Oracle 21c et 26ai, MongoDB 8, Redis 5 à 8 et DynamoDB Local.

La prise en charge de Redshift s’appuie sur la documentation de Redshift. Elle n’a pas encore été testée avec un cluster réel.

## DuckDB

DuckDB 2.0 est inclus dans ripgrip. Sélectionnez un fichier, ou laissez **Fichier** vide pour travailler en mémoire. Les tables en mémoire sont supprimées à la fermeture de ripgrip.

: Tant qu’un fichier DuckDB est ouvert dans ripgrip, les autres programmes ne peuvent pas l’ouvrir. Pour partager le fichier avec des programmes qui le lisent seulement, sélectionnez **Lecture seule** sur la page Options de la source de données.

## ClickHouse

ripgrip se connecte à ClickHouse en HTTP, sur le port 8123, ou sur le port 8443 avec TLS.

Vous pouvez modifier les lignes dans l’onglet d’une table. ClickHouse n’a pas de transactions, les modifications sont donc enregistrées une par une. Les colonnes de la clé de tri et les lignes présentes plusieurs fois ne peuvent pas être modifiées.

: Les versions de ClickHouse antérieures à la 26.3 affichent les heures enregistrées dans le fuseau horaire du serveur, même si vous sélectionnez un autre **Fuseau horaire** dans les options.

## Oracle

ripgrip se connecte à Oracle 12 ou version ultérieure, sans le client Oracle. Le pilote d’Oracle inclus est encore une version bêta.

Saisissez le nom du service ou le SID dans **Service**. Pour vous connecter en tant qu’administrateur, saisissez un utilisateur comme `sys as sysdba`.

Oracle valide la transaction à chaque modification de la structure. Ces modifications ne peuvent donc pas être annulées par un rollback.

Pour afficher l’[état du serveur](status), l’utilisateur a besoin du droit `SELECT ANY DICTIONARY` ou du rôle `SELECT_CATALOG_ROLE`.

: Sur les serveurs antérieurs à la version 23, une requête peut appeler une fonction qui modifie des données, même si la source de données est en **Lecture seule**.

## Authentification

Vous pouvez vous connecter avec un nom d’utilisateur et un mot de passe. Si le serveur le permet, vous pouvez aussi utiliser un certificat. Les connexions SSH sont disponibles pour toutes les bases de données.

Pour SQL Server, vous pouvez aussi sélectionner l’une des méthodes suivantes dans **Connexion**, sur la page « Options » de la source de données :

- **Azure CLI** : le compte Microsoft Entra avec lequel vous êtes connecté à `az`
- **Navigateur (Entra ID)** : un compte Microsoft Entra que vous sélectionnez dans le navigateur. Nécessite l’ID client d’une application avec l’URI de redirection `http://localhost`
- **Principal de service** : une application Microsoft Entra, avec son ID client et son secret client
- **Compte Windows** : le compte de l’utilisateur actuel, sous Windows
- **Kerberos** : le ticket de `kinit`, sous macOS et Linux

Les connexions avec Microsoft Entra et avec le compte Windows n’ont pas encore été testées avec Azure SQL ni dans un véritable domaine Windows.

L’authentification IAM pour RDS et Redshift n’est pas prise en charge.
