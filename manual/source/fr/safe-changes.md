# Confirmation et annulation des modifications

## Lecture seule et confirmation
where: Source de données > Options

**Lecture seule** bloque toutes les modifications. **Demander avant de modifier** affiche chaque modification et ne l’exécute qu’après votre
confirmation. La touche {=enter} ne lance pas l’exécution.

![La demande de confirmation avant un UPDATE](ask)

Nous recommandons d’activer l’une de ces options pour les bases de production.

## Avertissements avant les instructions risquées
menu: ripgrip > Réglages

Quelles que soient les options de la source de données, ripgrip demande une confirmation avant d’exécuter ces instructions :

- `UPDATE` et `DELETE` sans `WHERE`
- les instructions qui suppriment des données, telles que `DROP` et `TRUNCATE`
- les modifications de la structure qui verrouillent une grande table

![La demande de confirmation avant la suppression d’une table](risk)

Survolez **?** pour afficher des détails et des solutions de remplacement telles que `CREATE INDEX CONCURRENTLY`. Pour désactiver les avertissements,
décochez **Demander avant les modifications de schéma risquées** dans les réglages.

: ripgrip signale les verrous pour PostgreSQL, MySQL et SQL Server. Pour les autres bases de données, il ne signale que les pertes de données. Si vous
exécutez un fichier `.sql` entier, vous ne recevez aucun avertissement.

## Annulation des modifications exécutées
menu: Exécuter > Annuler les modifications exécutées
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

ripgrip conserve pendant 7 jours les anciennes lignes d’une instruction `UPDATE` ou `DELETE`. Choisissez l’instruction dans la liste, vérifiez les
lignes et annulez la modification.

![Trois lignes d’un UPDATE dont l’ancienne ville serait rétablie](undo)

ripgrip ne rétablit pas les lignes qui ont encore changé depuis, sauf si vous cochez l’option qui les concerne.

: Vous pouvez annuler des instructions isolées sur des tables avec une clé primaire, jusqu’à 10 000 lignes ou 32 MB. Vous ne pouvez pas annuler
`TRUNCATE`, `DROP` ni la suppression de lignes par l’intermédiaire d’une clé étrangère. Si ripgrip n’a pas pu conserver les anciennes lignes, un
message l’indique dans la sortie.

ripgrip enregistre les anciennes lignes sur votre ordinateur, dans un fichier que seul votre compte peut lire. Il les supprime si vous décochez
**Garder les anciennes lignes pour annuler** dans les réglages.
