# DynamoDB

## Se connecter

Sélectionnez un profil AWS et une région, ou saisissez une clé d’accès. Pour vous connecter à DynamoDB Local, saisissez `http://localhost:8000` comme endpoint.

## Éléments

Vous pouvez modifier les éléments de la même manière que les lignes d’une [table](editing). Pour ajouter un attribut, cliquez sur **Nouvel attribut…**. Pour supprimer un attribut, videz sa cellule.

: Vous pouvez envoyer jusqu’à 100 éléments à la fois. Les attributs de clé ne peuvent pas être modifiés.

## Console

Dans la console, les requêtes s’écrivent en PartiQL.

```sql
> SELECT * FROM "orders"
> WHERE customer = 'ada@example.com';|>
```

Si la condition ne contient ni la clé de la table ni celle d’un index, DynamoDB lit toute la table. Dans ce cas, AWS vous facture toutes les données lues.

Vous pouvez consulter la taille, les index et la capacité des tables dans l’[état du serveur](status).
