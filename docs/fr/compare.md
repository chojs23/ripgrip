# Comparaison

## Comparer la structure
where: Clic droit sur un schéma > Comparer la structure

Vous pouvez afficher les différences entre deux schémas et modifier l’un d’eux pour qu’il corresponde à l’autre.

1. Sélectionnez le schéma à modifier.
2. Cochez les différences à appliquer. Les différences qui supprimeraient des données ne sont pas cochées par défaut.
3. Vérifiez le SQL en bas et cliquez sur **Appliquer…**. Pour modifier le SQL avant de l’exécuter, cliquez sur **Ouvrir dans la console**.

![Modification de staging d’après shop](compare-structure)

Pour comparer deux tables, vues ou routines, sélectionnez-les dans l’explorateur, faites un clic droit dessus et sélectionnez **Comparer la structure…**.

Si le schéma à modifier est constitué de [fichiers SQL](data-sources#sql-files), cliquez sur **Mettre à jour les fichiers…** pour écrire les différences dans les fichiers.

: Les deux schémas doivent appartenir au même type de base de données. L’ordre des colonnes n’est pas comparé.

## Comparer les données
where: Clic droit sur une table > Comparer les données

Les lignes de deux tables qui ont la même clé primaire sont comparées entre elles. Les lignes ajoutées s’affichent en vert et les lignes supprimées en gris. Les cellules dont les valeurs diffèrent affichent les deux valeurs.

![Les lignes différentes, avec les anciennes et les nouvelles valeurs](compare-data)

Pour appliquer les différences à une table, vérifiez le SQL et envoyez-le comme lorsque vous [modifiez des données](editing#submit). Pour ne comparer qu’une partie des lignes, saisissez une condition. Jusqu’à 10 000 différences sont affichées.

## Comparer des résultats
where: Clic droit sur l’onglet d’un résultat > Comparer avec

Vous pouvez comparer deux résultats de requêtes, même s’ils proviennent de sources de données différentes. Seules les lignes chargées sont comparées.

## Modifications depuis la dernière exécution
menu: Exécuter > Réexécuter et afficher les modifications

Vous pouvez réexécuter une requête et voir quelles lignes ont changé depuis la dernière exécution. Cliquez sur **Réexécuter et afficher les modifications** sous le résultat.

![Les lignes qui ont changé depuis la dernière exécution](query-changes)

Pour revenir au résultat, cliquez sur **Revenir à toutes les lignes**.

## Comparer des textes
menu: Modifier > Comparer avec

Vous pouvez comparer le texte d’une console ou d’un fichier avec une autre console, un autre fichier ou le presse-papiers. Cliquez sur une flèche pour copier la ligne de l’autre côté.

![Une console et le presse-papiers](compare-texts)
