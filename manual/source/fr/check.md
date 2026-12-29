# Vérification d’une base
Cherche des problèmes courants dans la structure, avec l’instruction qui corrige chacun.

where: Clic droit sur une source ou une base de données > Vérifier la base
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

![Deux clés étrangères sans index](checkup)

| Liste | Problème |
| --- | --- |
| **Index manquants** | Une clé étrangère n’a pas d’index : les suppressions et les jointures lisent toute la table |
| **Index inutilisés** | Un index coûte du temps à chaque écriture, mais aucune requête ne s’en est servie |
| **Doublons** | Un autre index commence par les mêmes colonnes |
| **Sans clé primaire** | Rien ne distingue les lignes |

Sélectionnez une ligne et cliquez sur **Créer l’index…** ou **Supprimer l’index…**. Le SQL s’affiche avant l’exécution. Avec **Ne pas bloquer
l’écriture**, les autres peuvent continuer à travailler pendant ce temps.

: L’utilisation d’un index est comptée depuis le dernier redémarrage du serveur, et séparément sur chaque réplica. Laissez passer un
mois représentatif avant d’en supprimer un.
