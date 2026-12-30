# Vérification de la base de données

where: Clic droit sur une source ou une base de données > Vérifier la base
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

La vérification recherche les problèmes courants liés aux index et aux clés et crée le SQL pour les corriger.

![Deux clés étrangères sans index](checkup)

| Liste | Problème |
| --- | --- |
| **Index manquants** | Une clé étrangère n’a pas d’index. Les suppressions et les jointures lisent donc toute la table |
| **Index inutilisés** | L’index ralentit l’écriture, mais aucune requête ne l’utilise |
| **Doublons** | Un autre index commence par les mêmes colonnes |
| **Sans clé primaire** | La table n’a pas de clé qui identifie ses lignes |

Sélectionnez une ligne et cliquez sur **Créer l’index…** ou **Supprimer l’index…**. ripgrip affiche le SQL avant de l’exécuter. Si vous cochez **Ne
pas bloquer l’écriture**, les autres utilisateurs peuvent écrire dans la table pendant l’exécution de l’instruction.

: Pour **Index inutilisés**, le serveur compte les utilisations à partir de la date affichée en haut à droite, par exemple « Depuis le 2026-12-01 ». MySQL, MariaDB et SQL Server recommencent à zéro après chaque redémarrage. Si la date est récente, la liste peut contenir des index dont vous avez besoin. Chaque réplica compte ses propres utilisations.
