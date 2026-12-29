# Modifier sans risque
Ce qui évite de modifier la mauvaise chose, et ce qui aide quand c’est arrivé.

## Lecture seule et confirmation
where: Source de données > Options

**Lecture seule** ne laisse rien passer. **Demander avant de modifier** montre ce qui va se produire, et {=enter} ne confirme pas par mégarde.

![La question avant un UPDATE](ask)

Pour une base de production, activez au moins l’une des deux.

## Avertissements avant les instructions risquées
menu: ripgrip > Réglages

Quelle que soit la source de données, ripgrip demande avant d’exécuter :

- un `UPDATE` ou un `DELETE` sans `WHERE`
- une instruction qui perd des données, comme `DROP` ou `TRUNCATE`
- une modification de la structure qui bloquerait une grande table pour les autres

![La question avant la suppression d’une table](risk)

Le **?** en dit plus, par exemple que `CREATE INDEX CONCURRENTLY` ne bloquerait personne. Pour désactiver ces questions, décochez
**Demander avant les modifications de schéma risquées** dans les réglages.

: Les verrous sont connus pour PostgreSQL, MySQL et SQL Server. Pour les autres, seule la perte de données est signalée. Un fichier `.sql` exécuté
en entier ne demande rien.

## Annuler une modification déjà exécutée
menu: Exécuter > Annuler les modifications exécutées
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

Quand vous exécutez un `UPDATE` ou un `DELETE`, ripgrip garde les anciennes lignes pendant 7 jours. Choisissez l’instruction dans la liste, vérifiez
les lignes, puis restaurez-les.

![Trois lignes d’un UPDATE qui retrouveraient leur ancienne ville](undo)

Si une ligne a encore changé depuis, ripgrip le signale et la laisse de côté, sauf si vous la cochez.

: Cela concerne les instructions isolées sur des tables avec une clé primaire, jusqu’à 10 000 lignes ou 32 MB. Sont exclus `TRUNCATE`, `DROP` et les
lignes supprimées en cascade par une clé étrangère. La sortie indique quand des lignes ne sont pas gardées.

Les anciennes lignes sont dans un fichier de votre ordinateur que vous seul pouvez lire. Si vous décochez **Garder les anciennes lignes pour
annuler** dans les réglages, elles sont supprimées et ripgrip n’en garde plus.
