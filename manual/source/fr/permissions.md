# Utilisateurs et droits

## Droits sur les tables et les schémas
where: Clic droit sur une table ou un schéma > Droits
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server

Sélectionnez un utilisateur ou un rôle à gauche et cochez les droits à accorder. Vérifiez le SQL en dessous et cliquez sur **Appliquer** pour
l’exécuter.

![Les droits du rôle reporting sur orders](permissions)

Si un droit vient d’un rôle, du schéma ou de la qualité de propriétaire, son origine figure à côté.

## Utilisateurs et rôles
where: Clic droit sur une source de données > Utilisateurs et rôles

Vous pouvez créer des utilisateurs, modifier les mots de passe et attribuer des rôles.

: ripgrip n’affiche pas les droits sur des colonnes individuelles, et vous ne pouvez pas renommer les utilisateurs. Si vous modifiez le mot de passe
de l’utilisateur avec lequel la source de données se connecte, modifiez-le aussi dans la source de données.
