# Utilisateurs et droits

## Droits sur les tables et les schémas
where: Clic droit sur une table ou un schéma > Droits
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server

Vous pouvez accorder à des utilisateurs et à des rôles des droits sur une table ou un schéma.

1. Sélectionnez un utilisateur ou un rôle à gauche.
2. Cochez les droits à accorder. Pour révoquer un droit, décochez-le.
3. Vérifiez le SQL en bas et cliquez sur **Appliquer**.

![Les droits du rôle reporting sur orders](permissions)

Si un droit provient d’un rôle, du schéma ou du statut de propriétaire, son origine est indiquée à côté.

## Utilisateurs et rôles
where: Clic droit sur une source de données > Utilisateurs et rôles

Vous pouvez créer des utilisateurs, modifier des mots de passe et attribuer des rôles.

: Les droits sur des colonnes individuelles ne sont pas affichés, et les utilisateurs ne peuvent pas être renommés. Si vous modifiez le mot de passe de l’utilisateur avec lequel une source de données se connecte, modifiez-le aussi dans la source de données.
