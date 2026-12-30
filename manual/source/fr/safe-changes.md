# Confirmation et annulation des modifications

## Lecture seule et confirmation
where: Source de données > Options

**Lecture seule** bloque toutes les modifications. **Demander avant de modifier** affiche chaque modification et ne l’exécute qu’après votre
confirmation. La touche {=enter} ne lance pas l’exécution.

![La demande de confirmation avant un UPDATE](ask)

Il est recommandé d’activer l’une de ces options pour les bases de production.

## Avertissements avant les instructions risquées
menu: ripgrip > Réglages

ripgrip demande toujours une confirmation avant d’exécuter les instructions suivantes :

- `UPDATE` et `DELETE` sans `WHERE`
- les instructions qui suppriment des données, telles que `DROP` et `TRUNCATE`
- les modifications de la structure qui verrouillent une grande table

![La demande de confirmation avant la suppression d’une table](risk)

Survolez **?** pour afficher des détails et des solutions de remplacement telles que `CREATE INDEX CONCURRENTLY`. Pour désactiver les avertissements,
décochez **Demander avant les modifications de schéma risquées** dans les réglages.

: Les avertissements relatifs aux verrous sont disponibles pour PostgreSQL, MySQL et SQL Server. Pour les autres bases de données, ripgrip signale
uniquement les pertes de données. Aucun avertissement ne s’affiche lorsque vous exécutez un fichier `.sql` entier.

## Annulation des modifications exécutées
menu: Exécuter > Annuler les modifications exécutées
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

Lorsque vous exécutez une instruction `UPDATE` ou `DELETE`, ripgrip conserve les anciennes lignes pendant 7 jours. Choisissez l’instruction dans la
liste, vérifiez les lignes et annulez la modification.

![Trois lignes d’un UPDATE dont l’ancienne ville serait rétablie](undo)

Les lignes modifiées de nouveau après l’exécution de l’instruction ne sont pas rétablies, sauf si vous cochez l’option correspondante.

: Vous pouvez annuler des instructions isolées sur des tables avec une clé primaire, jusqu’à 10 000 lignes ou 32 MB. L’annulation n’est pas possible
pour `TRUNCATE`, `DROP` et les lignes supprimées par l’intermédiaire d’une clé étrangère. Si les anciennes lignes n’ont pas pu être conservées, un
message s’affiche dans la sortie.

Les anciennes lignes sont enregistrées sur votre ordinateur, dans un fichier lisible uniquement avec votre compte. Si vous décochez **Garder les
anciennes lignes pour annuler** dans les réglages, les lignes enregistrées sont supprimées.
