# Graphiques, cartes et résumé de colonne

## Graphique
where: Bouton avec des barres, au-dessus d’une table ou d’un résultat

Choisissez les colonnes pour X et Y. ripgrip regroupe les lignes de même valeur X et calcule la somme, la moyenne ou le nombre. Vous pouvez regrouper
les dates par jour, semaine, mois ou année. Si vous choisissez une colonne dans **Séparer par**, le graphique affiche une courbe pour chacune de ses
valeurs.

![Les commandes, avec une courbe par statut](chart)

Vous avez le choix entre des barres, une ligne et des points. Pour un histogramme, choisissez **Intervalles (histogramme)** pour X.

Avec le bouton de droite, vous pouvez enregistrer le graphique au format PNG ou SVG, ou le copier dans le presse-papiers.

: Le graphique ne représente que les lignes chargées. Il contient jusqu’à 8 courbes et réunit les autres valeurs sous « Autres ». Sous Linux, vous ne
pouvez pas copier un graphique.

## Carte
where: Bouton avec une carte, au-dessus d’une table ou d’un résultat

Le bouton apparaît si la table contient une colonne avec des positions géographiques. ripgrip prend en charge les géométries de PostGIS et de MySQL,
GeoJSON, WKT, ainsi que la latitude et la longitude dans deux colonnes. Cliquez sur un point pour sélectionner sa ligne.

![Neuf magasins sur la carte](map)

La carte affiche les côtes, les frontières et les villes, mais pas les rues. Elle fonctionne sans connexion Internet.

## Résumé d’une colonne
where: Clic droit sur un nom de colonne > Résumé de la colonne

Le résumé indique le nombre de valeurs vides et de valeurs distinctes, le minimum, le maximum et la distribution. Pour les colonnes de texte, il
affiche les valeurs les plus fréquentes. Cliquez sur une valeur pour l’utiliser comme filtre.

![Le résumé d’une colonne de nombres](summary)

: Pour une table, ripgrip lit jusqu’à 1 000 000 de lignes. Cliquez sur **Lire toutes les lignes** pour lire les lignes restantes.
