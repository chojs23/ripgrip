# Utilisateurs et droits
Voir qui a le droit de faire quoi, et le changer.

## Droits sur un objet
where: Clic droit sur une table ou un schéma > Droits
for: PostgreSQL, CockroachDB, MySQL, MariaDB, SQL Server

Choisissez un utilisateur ou un rôle à gauche et cochez ses droits. Le SQL est en bas, et rien ne se passe avant **Appliquer**.

![Les droits du rôle reporting sur orders](permissions)

Un droit peut aussi venir d’un rôle, du schéma entier ou du fait d’être propriétaire. ripgrip l’indique à côté.

## Utilisateurs et rôles
where: Clic droit sur une source de données > Utilisateurs et rôles

Créer des utilisateurs, changer leur mot de passe et leur attribuer des rôles.

: Les droits sur des colonnes isolées ne sont pas affichés. Les utilisateurs ne peuvent pas être renommés. Si vous changez le mot de passe de votre
propre utilisateur, changez-le aussi dans la source de données.
