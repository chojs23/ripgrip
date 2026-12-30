# DynamoDB

## Connexion

Choisissez un profil AWS et une région, ou saisissez une clé d’accès. Pour DynamoDB Local, saisissez l’endpoint `http://localhost:8000`.

## Éléments

Vous modifiez les éléments comme les lignes d’une [table](editing). Cliquez sur **Nouvel attribut…** pour ajouter un attribut. Pour en supprimer un,
videz sa cellule.

: Vous pouvez envoyer jusqu’à 100 éléments à la fois. Vous ne pouvez pas modifier les attributs de la clé.

## Console

La console utilise PartiQL.

```sql
> SELECT * FROM "orders"
> WHERE customer = 'ada@example.com';|>
```

Si la condition ne contient ni la clé de la table ni celle d’un index, DynamoDB lit toute la table, et AWS facture toutes les données lues.

L’[état du serveur](status) indique la taille, les index et la capacité des tables.
