// Vérifie lib/saisie.ts : `node --test src/lib/saisie.test.ts`
import { test } from "node:test";
import assert from "node:assert/strict";
import { montantIllisible } from "./montant.ts";
import { lireLigne, lirePlafond, lirePourcentage, lireQuantite, repartirRemise } from "./saisie.ts";

test("E10 : une quantité effacée n'est pas 1", () => {
  for (const t of ["", " ", "0", "0,0", "abc", "-2", "1,2,3"]) assert.equal(lireQuantite(t), null, `« ${t} »`);
  for (const [t, n] of [["3", 3], ["2,5", 2.5], ["2.5", 2.5], [" 12 ", 12], ["1 000", 1000], ["0,25", 0.25], [",5", 0.5]] as const) {
    assert.equal(lireQuantite(t), n, `« ${t} »`);
  }
});

test("E10 : un prix à 0 reste 0, un prix effacé se redemande", () => {
  assert.deepEqual(lireLigne("2", "0"), { ok: true, quantite: 2, prix: 0, montant: 0 });
  const efface = lireLigne("2", "");
  assert.ok(!efface.ok && /0 pour un cadeau/.test(efface.motif));
  assert.equal(lireLigne("", "1500").ok, false);
  assert.deepEqual(lireLigne("2,5", "15.000"), { ok: true, quantite: 2.5, prix: 15_000, montant: 37_500 });
});

test("E8 : « 2,5 » % se lit deux et demi", () => {
  assert.equal(lirePourcentage("2,5"), 2.5);
  assert.equal(lirePourcentage("2.5"), 2.5);
  assert.equal(lirePourcentage("100"), 100);
  assert.equal(lirePourcentage("0"), 0);
  for (const t of ["", "120", "-3", "2,5,1", "dix"]) assert.equal(lirePourcentage(t), null, `« ${t} »`);
});

test("H5 : un plafond de « 50.000 » F vaut cinquante mille", () => {
  assert.equal(lirePlafond("50.000", "F"), 50_000);
  assert.equal(lirePlafond("50 000", "F"), 50_000);
  assert.equal(lirePlafond("0", "F"), 0, "0 est un plafond, pas « aucun »");
  assert.equal(lirePlafond("", "F"), null);
  assert.equal(lirePlafond("12,5", "%"), 12.5);
  assert.equal(lirePlafond("", "%"), null);
  assert.ok(Number.isNaN(lirePlafond("beaucoup", "F")));
  assert.equal(lirePlafond("150", "%"), 150, "lu tel quel : le serveur le refuse et dit pourquoi");
});

test("filtre de montant : vide n'est pas illisible", () => {
  for (const t of ["", " ", "0", "15.000", "15 000 F"]) assert.equal(montantIllisible(t), false, `« ${t} »`);
  for (const t of ["abc", "-5", "99999999999999999999"]) assert.equal(montantIllisible(t), true, `« ${t} »`);
});

const somme = (l: { quantite: number }[], prix: number[]) => l.reduce((s, x, i) => s + Math.round(prix[i] * x.quantite), 0);

test("E8 : une remise en francs retombe juste dès qu'un prix à l'unité le permet", () => {
  // La dernière ligne (3 pièces) ne peut pas porter le reste ; la première, si.
  const l = [{ puBrut: 5_000, quantite: 1 }, { puBrut: 10_000, quantite: 3 }];
  const r = repartirRemise(l, 1_000, true);
  assert.equal(r.total, 34_000);
  assert.equal(r.appliquee, 1_000);
  assert.equal(somme(l, r.prix), r.total);
});

test("E8 : quand elle ne peut pas tomber juste, l'écart se voit et reste au plus près", () => {
  const r = repartirRemise([{ puBrut: 10_000, quantite: 3 }], 1_000, true);
  assert.deepEqual(r.prix, [9_667]);
  assert.equal(r.appliquee, 999);
});

test("E8 : deux lignes se compensent quand aucune ne suffit seule", () => {
  // 3 × 995 et 2 × 700 : tout se compose avec des 3 et des 2, sauf 1 F.
  const l = [{ puBrut: 995, quantite: 3 }, { puBrut: 700, quantite: 2 }];
  for (let v = 2; v <= 1_000; v++) assert.equal(repartirRemise(l, v, true).appliquee, v, `remise ${v}`);
});

test("la remise ne passe ni sous zéro ni au-dessus du prix", () => {
  const l = [{ puBrut: 100, quantite: 2 }, { puBrut: 3, quantite: 1 }];
  assert.deepEqual(repartirRemise(l, 203, true).prix, [0, 0]);
  assert.deepEqual(repartirRemise(l, 0, true).prix, [100, 3]);
  for (let v = 0; v <= 203; v++) {
    const r = repartirRemise(l, v, true);
    r.prix.forEach((p, i) => assert.ok(p >= 0 && p <= l[i].puBrut, `remise ${v}`));
    assert.equal(r.appliquee, v, `remise ${v}`);
  }
  assert.deepEqual(repartirRemise([], 500, true), { prix: [], totalBrut: 0, total: 0, appliquee: 0 });
});
