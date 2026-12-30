# Vérification de la base de données

where: Clic droit sur une source ou une base de données > Vérifier la base
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

La vérification recherche les problèmes courants liés aux index et aux clés et crée le SQL qui permet de les corriger.

![Deux clés étrangères sans index](checkup)

| Liste | Problème |
| --- | --- |
| **Index manquants** | Une clé étrangère n’a pas d’index. Les suppressions et les jointures lisent donc toute la table |
| **Index inutilisés** | L’index ralentit l’écriture, mais aucune requête ne l’utilise |
| **Doublons** | Un autre index commence par les mêmes colonnes |
| **Sans clé primaire** | Les lignes de la table ne peuvent pas être identifiées |

Sélectionnez une ligne et cliquez sur **Créer l’index…** ou **Supprimer l’index…**. ripgrip affiche le SQL avant de l’exécuter. Si vous cochez **Ne
pas bloquer l’écriture**, les autres utilisateurs peuvent écrire dans la table pendant l’exécution de l’instruction.

: L’utilisation des index est comptée depuis le dernier redémarrage du serveur, et séparément sur chaque réplica. Si le serveur a redémarré récemment,
un index nécessaire peut figurer dans la liste des index inutilisés.
