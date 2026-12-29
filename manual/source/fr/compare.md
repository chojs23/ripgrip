# Comparer
Trouve les différences entre deux schémas, tables, résultats ou textes, et écrit le SQL qui les supprime.

## Structure
where: Clic droit sur un schéma > Comparer la structure

Choisissez le côté à modifier. Chaque différence a une case, et le SQL en bas contient ce qui est coché. Les différences qui supprimeraient des données
ne sont pas cochées au départ.

![staging serait modifié d’après shop](compare-structure)

**Appliquer…** exécute le SQL, et **Ouvrir dans la console** permet de le retoucher avant.

: Les deux schémas doivent être dans le même type de base. L’ordre des colonnes est ignoré.

## Données
where: Clic droit sur une table > Comparer les données

Les lignes sont associées par la clé primaire. Les nouvelles sont vertes, les supprimées grises, et les cellules modifiées montrent les deux valeurs.
Comme pour les [modifications](editing#submit), vous pouvez voir le SQL avant l’envoi.

![Les lignes qui diffèrent, avec les anciennes et les nouvelles valeurs](compare-data)

Une condition limite la comparaison aux lignes qui comptent. La liste va jusqu’à 10 000 différences.

## Résultats
where: Clic droit sur l’onglet d’un résultat > Comparer avec

Compare les lignes chargées de deux requêtes, même de sources de données différentes.

## Textes
menu: Modifier > Comparer avec

Compare une console ou un fichier avec un autre, ou avec le presse-papiers. Les flèches reprennent des lignes une à une.

![Une console et le presse-papiers](compare-texts)
