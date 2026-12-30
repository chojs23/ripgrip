# Plans d’exécution

## Affichage d’un plan
menu: Exécuter > Plan d’exécution
key: explain

Cette commande affiche le plan de l’instruction sous le curseur sous forme d’arborescence. La requête n’est pas exécutée. Toutes les valeurs sont donc
des estimations.

![Le plan d’une requête dans SQLite](plan)

Les étapes du niveau le plus profond sont exécutées en premier. Pour la plupart des bases de données, l’arborescence indique aussi le coût, le nombre
de lignes et la part du total de chaque étape.

## Mesure d’une requête
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server

Cliquez sur la flèche à côté du bouton du plan et choisissez **Exécuter et mesurer, puis annuler**. ripgrip exécute l’instruction, mesure les durées
et les nombres de lignes réels, puis annule l’instruction. Cette commande peut aussi être utilisée pour `UPDATE` et `DELETE`.

: L’annulation ne restitue pas les valeurs de séquence et n’a aucun effet sur les opérations qu’une fonction a effectuées en dehors de la base de
données.
