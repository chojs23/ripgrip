# Plans d’exécution

Un plan d’exécution décrit dans quel ordre et par quelles méthodes la base de données traite une requête.

## Afficher un plan
menu: Exécuter > Plan d’exécution
key: explain

Le plan de l’instruction sous le curseur s’affiche sous forme d’arborescence. La requête elle-même n’est pas exécutée. Tous les nombres sont donc des estimations.

![Le plan d’une requête dans SQLite](plan)

Les étapes les plus profondes de l’arborescence sont exécutées en premier. Pour la plupart des bases de données, le coût, le nombre de lignes et la part du total sont également indiqués pour chaque étape.

## Mesurer une requête
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, DuckDB

Pour connaître le nombre réel de lignes et les durées réelles, cliquez sur la flèche à côté du bouton du plan et sélectionnez **Exécuter et mesurer, puis annuler**.

: L’annulation ne réinitialise pas les valeurs des séquences. Les actions qu’une fonction effectue en dehors de la base de données ne sont pas annulées non plus.
