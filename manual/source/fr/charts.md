# Graphiques, cartes et résumés
Trois façons de voir ce que contient une table sans écrire de requête.

## Graphique
where: Bouton avec des barres, au-dessus d’une table ou d’un résultat

Choisissez les colonnes pour X et Y. Les lignes de même X sont regroupées par somme, moyenne ou nombre, et les dates par jour, semaine, mois ou année.
**Séparer par** trace une ligne pour chaque valeur d’une autre colonne.

![Les commandes, avec une ligne par statut](chart)

Il y a des barres, des lignes et des points. Pour un histogramme, choisissez **Intervalles (histogramme)** pour X.

Le bouton de droite enregistre le graphique en PNG ou en SVG, ou le copie pour un e-mail ou un document.

: Le graphique montre les lignes chargées, pas toute la table. Il trace au plus 8 lignes, le reste devient « Autres ». La copie ne fonctionne pas sous
Linux.

## Carte
where: Bouton avec une carte, au-dessus d’une table ou d’un résultat

Le bouton apparaît si une table contient des positions : géométries de PostGIS ou de MySQL, GeoJSON, WKT, ou deux colonnes de latitude et de longitude.
Un clic sur un point sélectionne sa ligne.

![Neuf magasins sur la carte](map)

La carte a des côtes, des frontières et des villes, mais pas de rues. Elle fait partie de ripgrip, rien n’est donc chargé depuis Internet.

## Résumé d’une colonne
where: Clic droit sur un nom de colonne > Résumé de la colonne

Le nombre de valeurs absentes et de valeurs distinctes, la plus petite, la plus grande et leur distribution. Pour les textes, les valeurs les plus
fréquentes. Un clic sur l’une d’elles filtre la table.

![Le résumé d’une colonne de nombres](summary)

: Pour une table, le serveur lit jusqu’à 1 000 000 de lignes. **Lire toutes les lignes** lit le reste.
