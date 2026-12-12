const {test}=require('node:test'),assert=require('node:assert/strict'),vm=require('node:vm');
const page=vm.runInNewContext(require('node:fs').readFileSync(require('node:path').join(__dirname,'../ui/recovery.js'),'utf8')+';historyPage');
const messages=Array.from({length:10000},(_,i)=>({seq:i+1,kind:i===9123?'clear':'chat'}));
test('10 000 сообщений: переход к началу, последним и найденному сообщению',()=>{
  assert.equal(page(messages,null,true).rows[0].seq,9881);
  assert.equal(page(messages,1,true).rows.length,120);
  assert.equal(page(messages,4200,true).rows[60].seq,4200);
});
test('Обход в обе стороны без пропусков и зацикливания',()=>{
 for(const direction of ['next','previous']){let id=direction==='next'?1:null;const ids=new Set();let n=0;
 do{const result=page(messages,id,true);result.rows.forEach(m=>ids.add(m.seq));id=result[direction];assert(++n<90);}while(id!=null);assert.equal(ids.size,10000);}
});
test('Граница очистки не раскрывает старые записи',()=>{assert.equal(page(messages,9125,false).rows[0].seq,9124);assert.equal(page([],null,false).rows.length,0);});
