# Plans d’exécution
Un plan montre comment le serveur obtient les lignes d’une requête, et où passe le temps.

## Afficher le plan d’une requête
menu: Exécuter > Plan d’exécution
key: explain

Le plan de l’instruction sous le curseur s’ouvre sous forme d’arbre. La requête n’est pas exécutée : tous les nombres sont des estimations.

![Le plan d’une requête dans SQLite](plan)

Il se lit de l’intérieur vers l’extérieur : les lignes les plus profondes s’exécutent en premier. Pour la plupart des serveurs, chaque étape indique
aussi son coût et son nombre de lignes. Une étape qui prend l’essentiel du temps se repère à sa part.

## Mesurer une requête

La flèche à côté du bouton des plans propose **Exécuter et mesurer, puis annuler**. L’instruction est réellement exécutée, avec les lignes et les
durées réelles, puis annulée. Cela vaut aussi pour `UPDATE` et `DELETE`.

for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server

: L’annulation ne rend pas les numéros déjà attribués par une séquence, et ce qu’une fonction fait en dehors de la base reste fait.
