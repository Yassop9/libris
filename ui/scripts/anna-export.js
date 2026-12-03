/* Favori local relu : lit uniquement les cartes publiques de la page déjà ouverte.
   Aucun accès aux cookies, stockage, comptes, téléchargement ou réseau fournisseur. */
export function exporterAnna(destination) {
  const origines=['https://annas-archive.gd','https://annas-archive.gl','https://annas-archive.pk'];
  if(!origines.includes(location.origin)||location.pathname!=='/search'){
    alert('Ouvre d’abord une page de résultats Anna’s Archive.');return;
  }
  const cartes=new Set();
  for(const a of document.querySelectorAll('a[href]')){
    let u;try{u=new URL(a.getAttribute('href'),location.origin)}catch{continue}
    if(u.origin!==location.origin||!/^\/md5\/[a-f0-9]{32}$/i.test(u.pathname))continue;
    const c=a.closest('tr')||a.closest('div.flex.pt-3');
    if(c)cartes.add(c);
    if(cartes.size>=40)break;
  }
  if(!cartes.size){alert('Aucune carte de livre trouvée. Termine la vérification humaine, ou importe la page HTML depuis le gestionnaire.');return}
  let html='<html><body>';
  for(const carte of cartes){
    const c=carte.cloneNode(true);
    c.querySelectorAll('script,style,iframe,object,embed,form,input,textarea,select,button').forEach(n=>n.remove());
    for(const n of [c,...c.querySelectorAll('*')]){
      for(const a of [...n.attributes])if(!['class','id','href','src','data-src'].includes(a.name))n.removeAttribute(a.name);
      if(n.hasAttribute('href')){
        let u;try{u=new URL(n.getAttribute('href'),location.origin)}catch{}
        if(u&&u.origin===location.origin&&/^\/md5\/[a-f0-9]{32}$/i.test(u.pathname))n.setAttribute('href',u.origin+u.pathname);
        else n.removeAttribute('href');
      }
    }
    html+=c.outerHTML;
  }
  html+='</body></html>';
  const url=new URL('/search',location.origin);url.searchParams.set('q',new URL(location.href).searchParams.get('q')||'');
  const payload=JSON.stringify({url:url.href,html});
  if(new TextEncoder().encode(payload).length>600000){alert('Cette page est trop volumineuse. Enregistre-la en HTML puis importe-la dans le gestionnaire.');return}
  window.open(destination+'#search/anna-import='+encodeURIComponent(payload),'_blank','noopener');
}
