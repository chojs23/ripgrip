# DynamoDB
Tables et éléments, avec PartiQL dans la console.

## Se connecter

Choisissez le profil de votre configuration AWS et la région, ou saisissez une clé d’accès. Pour DynamoDB Local, l’endpoint est
`http://localhost:8000`.

## Éléments

Les éléments se modifient comme les lignes d’une [table](editing). **Nouvel attribut…** ajoute un attribut, et vider une cellule le retire.

: Jusqu’à 100 éléments sont envoyés à la fois. Les attributs de la clé ne sont pas modifiables.

## Console

```sql
> SELECT * FROM "orders"
> WHERE customer = 'ada@example.com';|>
```

Sans la clé de la table ou un index dans la condition, DynamoDB lit toute la table, et cette lecture est facturée.

L’[état](status) montre les tables avec leur taille, leurs index et leur capacité.
