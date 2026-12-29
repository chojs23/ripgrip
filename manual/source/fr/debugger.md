# Débogueur
Exécute une fonction PL/pgSQL pas à pas, avec ses variables.

## Avant la première fois
for: PostgreSQL

Le serveur a besoin de l’extension `pldbgapi`, et il faut en général être superutilisateur :

```sql
CREATE EXTENSION pldbgapi;
```

Elle fait partie de nombreux installeurs, mais pas de la plupart des bases dans le cloud.

## Déboguer une routine
where: Clic droit sur une routine > Déboguer
key: debug.resume

1. Cliquez à côté d’un numéro de ligne pour poser un point d’arrêt.
2. Vérifiez le SQL qui appelle la routine et complétez les arguments. Pour un trigger, écrivez une instruction qui le déclenche.
3. Appuyez sur {debug.resume}.

L’exécution s’arrête au premier point d’arrêt. Les variables et la pile d’appels sont en dessous, et vous pouvez changer la valeur d’une variable.

| | |
| --- | --- |
| {debug.over} | Ligne suivante |
| {debug.into} | Entrer dans la routine que cette ligne appelle |
| {debug.out} | En ressortir |
| {debug.caret} | Continuer jusqu’au curseur |
| {debug.resume} | Continuer jusqu’au point d’arrêt suivant |
| {debug.stop} | Arrêter |

Avec **Annuler les modifications à la fin**, tout ce que la routine a écrit est annulé.

: Les variables de type record ne sont pas affichées. Une procédure avec son propre `COMMIT` ne peut pas s’exécuter avec cette annulation.
