// lib/tvaPanier.ts — le panier suit le taux de TVA de ses articles.
//
// Un panier ouvert avant que la boutique coupe la TVA gardait 18 % sur ses
// lignes, et le serveur refuse une ligne taxée quand la TVA est coupée.
// Seul le taux se remet : le prix tapé, la quantité et l'unité restent.
//
// Pur : vérifié par `tvaPanier.test.ts`.

interface ArticleTaxe { id: string; taux_tva_defaut?: number }

/** L'article avec son taux frais ; le même objet si rien ne change, ou
 *  si la liste relue ne le connaît pas. */
export function avecTauxFrais<A extends ArticleTaxe>(article: A, frais: ArticleTaxe[]): A {
  const taux = frais.find(a => a.id === article.id)?.taux_tva_defaut;
  return taux === undefined || taux === article.taux_tva_defaut
    ? article : { ...article, taux_tva_defaut: taux };
}

/** Les lignes avec le taux frais de leur article ; le même tableau si
 *  rien ne change. */
export function remettreTaux<L extends { article: ArticleTaxe }>(lignes: L[], frais: ArticleTaxe[]): L[] {
  let change = false;
  const neuves = lignes.map(l => {
    const article = avecTauxFrais(l.article, frais);
    if (article === l.article) return l;
    change = true;
    return { ...l, article };
  });
  return change ? neuves : lignes;
}
