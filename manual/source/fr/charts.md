# Graphiques, cartes et résumé de colonne

## Graphique
where: Bouton avec des barres, au-dessus d’une table ou d’un résultat

Choisissez les colonnes pour X et Y. Les lignes qui ont la même valeur X sont regroupées sous forme de somme, de moyenne ou de nombre. Les dates
peuvent être regroupées par jour, semaine, mois ou année. Si vous choisissez une colonne dans **Séparer par**, le graphique affiche une courbe pour
chacune de ses valeurs.

![Les commandes, avec une courbe par statut](chart)

Le graphique peut être affiché sous forme de barres, de ligne ou de points. Pour un histogramme, choisissez **Intervalles (histogramme)** pour X.

Le bouton de droite permet d’enregistrer le graphique au format PNG ou SVG, ou de le copier dans le presse-papiers.

: Le graphique ne représente que les lignes chargées. Il contient au maximum 8 courbes, et les autres valeurs sont regroupées sous « Autres ». La
copie n’est pas prise en charge sous Linux.

## Carte
where: Bouton avec une carte, au-dessus d’une table ou d’un résultat

Le bouton s’affiche si la table contient une colonne avec des positions géographiques. Sont pris en charge les géométries de PostGIS et de MySQL,
GeoJSON, WKT, ainsi que la latitude et la longitude dans deux colonnes. Cliquez sur un point pour sélectionner sa ligne.

![Neuf magasins sur la carte](map)

La carte affiche les côtes, les frontières et les villes, mais pas les rues. Elle fonctionne sans connexion Internet.

## Résumé d’une colonne
where: Clic droit sur un nom de colonne > Résumé de la colonne

Le résumé indique le nombre de valeurs vides et de valeurs distinctes, le minimum, le maximum et la distribution. Pour les colonnes de texte, il
affiche les valeurs les plus fréquentes. Cliquez sur une valeur pour l’utiliser comme filtre.

![Le résumé d’une colonne de nombres](summary)

: Pour une table, 1 000 000 de lignes sont lues au maximum. Cliquez sur **Lire toutes les lignes** pour lire les lignes restantes.
