# DynamoDB

## Connexion

Choisissez un profil AWS et une région, ou saisissez une clé d’accès. Pour DynamoDB Local, saisissez l’endpoint `http://localhost:8000`.

## Éléments

Les éléments se modifient comme les lignes d’une [table](editing). Pour ajouter un attribut, cliquez sur **Nouvel attribut…**. Pour supprimer un
attribut, videz sa cellule.

: Vous pouvez envoyer jusqu’à 100 éléments à la fois. Les attributs de la clé ne peuvent pas être modifiés.

## Console

La console utilise PartiQL.

```sql
> SELECT * FROM "orders"
> WHERE customer = 'ada@example.com';|>
```

Si la condition ne contient ni la clé de la table ni celle d’un index, DynamoDB lit toute la table. AWS facture toutes les données lues.

La taille, les index et la capacité des tables sont affichés dans l’[état du serveur](status).
