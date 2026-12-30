# Confirmer et annuler des modifications

## Lecture seule et confirmation
where: Source de données > Options

Pour éviter les modifications accidentelles, vous pouvez activer les options suivantes pour une source de données. Nous vous recommandons d’activer l’une d’elles pour les bases de production.

- **Lecture seule** bloque toutes les modifications.
- **Demander avant de modifier** affiche chaque modification et ne l’exécute qu’après votre confirmation.

![La demande de confirmation avant un UPDATE](ask)

Pour exécuter l’instruction, cliquez sur **Exécuter**. Le bouton **Annuler** est sélectionné par défaut afin d’éviter une exécution accidentelle.

## Avertissements avant les instructions risquées
menu: ripgrip > Réglages

Quelles que soient les options de la source de données, une demande de confirmation s’affiche avant l’exécution des instructions suivantes :

- `UPDATE` et `DELETE` sans `WHERE`
- Les instructions qui suppriment des données, telles que `DROP` et `TRUNCATE`
- Les modifications de la structure qui verrouillent une grande table

![La demande de confirmation avant la suppression d’une table](risk)

Placez le pointeur sur **?** pour afficher des détails et des solutions de remplacement telles que `CREATE INDEX CONCURRENTLY`. Si vous ne souhaitez pas recevoir ces avertissements, décochez **Demander avant les modifications de schéma risquées** dans les réglages.

: Les avertissements relatifs aux verrous ne s’affichent que pour PostgreSQL, MySQL et SQL Server. Pour les autres bases de données, un avertissement ne s’affiche que si des données risquent d’être supprimées. Aucun avertissement ne s’affiche lorsque vous exécutez un fichier `.sql` entier.

## Annuler des modifications exécutées
menu: Exécuter > Annuler les modifications exécutées
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server, SQLite

Vous pouvez annuler des instructions `UPDATE` et `DELETE` déjà exécutées. Les anciennes lignes sont conservées pendant 7 jours. Sélectionnez l’instruction dans la liste, vérifiez les lignes et annulez la modification.

![Trois lignes d’un UPDATE dont l’ancienne ville serait rétablie](undo)

Les lignes qui ont de nouveau été modifiées entre-temps ne sont pas restaurées. Pour les restaurer également, cochez l’option correspondante.

: Seules les instructions isolées sur des tables avec une clé primaire peuvent être annulées. Jusqu’à 10 000 lignes ou 32 MB sont conservés. Il n’est pas possible d’annuler `TRUNCATE`, `DROP` ni la suppression de lignes par l’intermédiaire d’une clé étrangère. Si les anciennes lignes n’ont pas pu être conservées, un message s’affiche dans la sortie.

Les anciennes lignes sont enregistrées sur votre ordinateur, dans un fichier que seul votre compte peut lire. Si vous décochez **Garder les anciennes lignes pour annuler** dans les réglages, les lignes enregistrées sont supprimées.
