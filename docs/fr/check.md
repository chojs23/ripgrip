# Vérification de la base de données

where: Clic droit sur une source ou une base de données > Vérifier la base
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, Oracle, SQLite

Vous pouvez rechercher les problèmes courants liés aux index et aux clés, et créer le SQL qui permet de les corriger.

![Deux clés étrangères sans index](checkup)

| Liste | Problème |
| --- | --- |
| **Index manquants** | Une clé étrangère n’a pas d’index. Les suppressions et les jointures lisent toute la table |
| **Index inutilisés** | Aucune requête n’utilise l’index. Il ne fait que ralentir l’écriture |
| **Doublons** | Un autre index commence par les mêmes colonnes |
| **Sans clé primaire** | La table n’a pas de clé qui identifie ses lignes |

Sélectionnez un élément et cliquez sur **Créer l’index…** ou **Supprimer l’index…** pour afficher le SQL qui sera exécuté. Si vous cochez **Ne pas bloquer l’écriture**, les autres utilisateurs peuvent écrire dans la table pendant l’exécution de l’instruction.

: La liste **Index inutilisés** repose sur les statistiques d’utilisation du serveur. La date en haut à droite, par exemple « Depuis le 2026-12-01 », est celle à laquelle le serveur a commencé à compter. Si cette date est récente, la liste peut contenir des index nécessaires. Avec MySQL, MariaDB et SQL Server, les statistiques sont réinitialisées à chaque redémarrage du serveur. L’utilisation sur les réplicas est comptée séparément.
