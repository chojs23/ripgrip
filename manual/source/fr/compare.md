# Comparaison

## Comparaison de la structure
where: Clic droit sur un schéma > Comparer la structure

Choisissez le schéma à modifier. Le SQL en dessous contient les modifications pour toutes les différences cochées. Au départ, ripgrip ne coche pas les
différences qui supprimeraient des données.

![Modification de staging d’après shop](compare-structure)

Cliquez sur **Appliquer…** pour exécuter le SQL, ou sur **Ouvrir dans la console** pour le modifier au préalable.

: Les deux schémas doivent appartenir au même type de base de données. ripgrip ne compare pas l’ordre des colonnes.

## Comparaison des données
where: Clic droit sur une table > Comparer les données

ripgrip associe les lignes d’après la clé primaire. Les nouvelles lignes sont vertes, les lignes supprimées grises. Dans les cellules modifiées, vous
voyez les deux valeurs. Vérifiez le SQL et envoyez-le comme pour la [modification des données](editing#submit).

![Les lignes différentes, avec les anciennes et les nouvelles valeurs](compare-data)

Pour ne comparer qu’une partie des lignes, saisissez une condition. La liste contient jusqu’à 10 000 différences.

## Comparaison des résultats
where: Clic droit sur l’onglet d’un résultat > Comparer avec

Cette commande compare les lignes chargées de deux résultats, même s’ils proviennent de sources de données différentes.

## Comparaison des textes
menu: Modifier > Comparer avec

Vous pouvez comparer une console ou un fichier avec une autre console, un autre fichier ou le presse-papiers. Cliquez sur une flèche pour copier une
ligne de l’autre côté.

![Une console et le presse-papiers](compare-texts)
