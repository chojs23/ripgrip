# Comparaison

## Comparaison de la structure
where: Clic droit sur un schéma > Comparer la structure

Choisissez le schéma à modifier. Le SQL affiché en dessous contient les modifications pour toutes les différences cochées. Les différences qui
supprimeraient des données ne sont pas cochées par défaut.

![Modification de staging d’après shop](compare-structure)

Cliquez sur **Appliquer…** pour exécuter le SQL, ou sur **Ouvrir dans la console** pour le modifier au préalable.

: Les deux schémas doivent appartenir au même type de base de données. L’ordre des colonnes n’est pas comparé.

## Comparaison des données
where: Clic droit sur une table > Comparer les données

Les lignes sont associées d’après la clé primaire. Les nouvelles lignes sont affichées en vert et les lignes supprimées en gris. Les cellules
modifiées affichent les deux valeurs. L’aperçu et l’envoi du SQL fonctionnent comme pour la [modification des données](editing#submit).

![Les lignes différentes, avec les anciennes et les nouvelles valeurs](compare-data)

Pour ne comparer qu’une partie des lignes, saisissez une condition. ripgrip affiche 10 000 différences au maximum.

## Comparaison des résultats
where: Clic droit sur l’onglet d’un résultat > Comparer avec

Cette commande compare les lignes chargées de deux résultats. Les résultats peuvent provenir de sources de données différentes.

## Comparaison des textes
menu: Modifier > Comparer avec

Vous pouvez comparer une console ou un fichier avec une autre console, un autre fichier ou le presse-papiers. Cliquez sur une flèche pour copier une
ligne de l’autre côté.

![Une console et le presse-papiers](compare-texts)
