# Graphiques, cartes et résumé de colonne

## Graphique
where: Bouton avec des barres, en dessous d’une table ou d’un résultat

Vous pouvez afficher une table ou un résultat de requête sous forme de graphique. Sélectionnez les colonnes des axes X et Y pour créer le graphique.

- Les lignes qui ont la même valeur X peuvent être regroupées pour en afficher la somme, la moyenne ou le nombre.
- Les dates peuvent être regroupées par jour, semaine, mois ou année.
- Si vous sélectionnez une colonne dans **Séparer par**, une courbe distincte s’affiche pour chaque valeur de cette colonne.

![Les commandes, avec une courbe par statut](chart)

Vous avez le choix entre des barres, des courbes et des points. Pour créer un histogramme, sélectionnez **Intervalles (histogramme)** pour l’axe X.

Cliquez sur le bouton de droite pour enregistrer le graphique dans un fichier PNG ou SVG, ou pour le copier dans le presse-papiers.

: Les graphiques ne tiennent compte que des lignes chargées. Jusqu’à 8 courbes sont affichées, et les autres valeurs sont regroupées sous « Autres ». Sous Linux, il n’est pas possible de copier un graphique dans le presse-papiers.

## Carte
where: Bouton avec une carte, en dessous d’une table ou d’un résultat

Les tables et les résultats qui contiennent des positions géographiques peuvent être affichés sur une carte. Le bouton de la carte n’est disponible que pour les types de positions suivants :

- Géométries PostGIS et MySQL
- GeoJSON et WKT
- Colonnes avec la latitude et la longitude

Cliquez sur un point de la carte pour sélectionner sa ligne.

![Neuf magasins sur la carte](map)

La carte affiche les côtes, les frontières et les villes, mais pas les rues. Vous pouvez l’utiliser sans connexion Internet.

## Résumé d’une colonne
where: Clic droit sur un nom de colonne > Résumé de la colonne

Vous pouvez afficher un résumé des valeurs d’une colonne. Il indique le nombre de valeurs vides et de valeurs distinctes, le minimum, le maximum et la distribution. Pour les colonnes de texte, les valeurs les plus fréquentes sont également répertoriées. Cliquez sur une valeur pour n’afficher que les lignes qui la contiennent.

![Le résumé d’une colonne de nombres](summary)

: Jusqu’à 1 000 000 de lignes d’une table sont lues. Pour inclure les lignes restantes, cliquez sur **Lire toutes les lignes**.
