// Vérifie lib/tvaPanier.ts : `node --test src/lib/tvaPanier.test.ts`
import { test } from "node:test";
import assert from "node:assert/strict";
import { avecTauxFrais, remettreTaux } from "./tvaPanier.ts";

const ligne = (id: string, taux: number | undefined) => ({
  id: `l-${id}`, quantite: 2, prix_pratique: 9_500, article: { id, nom: id, taux_tva_defaut: taux },
});

test("la TVA coupée descend dans le panier, le prix tapé reste", () => {
  const avant = [ligne("a", 0.18), ligne("b", 0)];
  const apres = remettreTaux(avant, [{ id: "a", taux_tva_defaut: 0 }, { id: "b", taux_tva_defaut: 0 }]);
  assert.deepEqual(apres[0], { ...avant[0], article: { ...avant[0].article, taux_tva_defaut: 0 } });
  assert.equal(apres[1], avant[1], "une ligne juste ne bouge pas");
  assert.equal(avant[0].article.taux_tva_defaut, 0.18, "l'ancien panier n'est pas modifié sur place");
});

test("la TVA remise remonte aussi", () => {
  assert.equal(remettreTaux([ligne("a", 0)], [{ id: "a", taux_tva_defaut: 0.18 }])[0].article.taux_tva_defaut, 0.18);
  const sansTaux: { id: string; taux_tva_defaut?: number } = { id: "a" };
  assert.equal(avecTauxFrais(sansTaux, [{ id: "a", taux_tva_defaut: 0.18 }]).taux_tva_defaut, 0.18);
});

test("rien à changer : le même panier, sans nouveau rendu", () => {
  const p = [ligne("a", 0.18), ligne("parti", 0.18)];
  assert.equal(remettreTaux(p, [{ id: "a", taux_tva_defaut: 0.18 }]), p, "un article absent garde le sien");
  assert.equal(remettreTaux(p, [{ id: "a" }]), p, "un taux absent ne vaut pas 0");
});
