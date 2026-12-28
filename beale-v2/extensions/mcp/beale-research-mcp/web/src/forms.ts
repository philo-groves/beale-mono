import { Explorer } from './store.js';
import { el,button,iconButton,icon } from './elements.js';

function modal(title:string,body:HTMLElement,actions:HTMLElement[]):HTMLDialogElement {
  const dialog=el('dialog','modal');dialog.setAttribute('aria-label',title);
  const header=el('div','modal-heading');header.append(el('h2','',title),iconButton('Close dialog',()=>dialog.close(),'close'));
  const footer=el('div','modal-actions');footer.append(...actions);dialog.append(header,body,footer);
  dialog.addEventListener('close',()=>dialog.remove());document.body.append(dialog);dialog.showModal();return dialog;
}
export function confirmDialog(title:string,message:string,confirm:string,action:()=>void):void {
  let dialog:HTMLDialogElement;
  dialog=modal(title,el('p','modal-copy',message),[button('Cancel',()=>dialog.close(),'form-button'),button(confirm,()=>{dialog.close();action();},'form-button')]);
}
function saveActions(state:Explorer,section:'identity'|'guidance'):HTMLElement {
  const row=el('div','form-actions');
  if(section==='identity') {
    const remove=button('Remove Workspace',()=>removeWorkspaceDialog(state),'form-button');remove.disabled=state.formSaving;row.append(remove);
  }
  const save=button(state.formSaving?'Saving…':'Save Changes',()=>{void state.saveForm(section);},'form-button save-button');
  save.dataset.save='true';save.disabled=!state.dirty()||state.formSaving;row.append(save);return row;
}
export function ruleDialog(state:Explorer):void {
  const input=el('textarea');input.maxLength=2000;input.setAttribute('aria-label','Rule');let dialog:HTMLDialogElement;
  const add=button('Add Rule',()=>{
    const rule=input.value.trim();if(!rule||state.form?.rules.includes(rule))return;
    dialog.close();void state.saveForm('rules',[...(state.form?.rules??[]),rule]);
  },'form-button');
  dialog=modal('Add Rule',input,[button('Cancel',()=>dialog.close(),'form-button'),add]);input.focus();
}
export function guidance(state:Explorer):HTMLElement {
  const wrap=el('div','guidance-view');if(!state.form)return wrap;
  if(state.guidanceView==='rules') {
    if(!state.form.rules.length)wrap.append(el('p','notice','No workspace rules recorded.'));
    state.form.rules.forEach((rule,index)=>{
      const row=el('div','rule-row');
      const remove=iconButton('Remove rule',()=>confirmDialog('Remove rule?',rule,'Remove rule',()=>{void state.saveForm('rules',state.form?.rules.filter((_,i)=>i!==index));}),'trash');
      remove.disabled=state.formSaving;row.append(el('p','',rule),remove);wrap.append(row);
    });
  } else {
    const box=el('div','settings-form guidance-form'),label=el('label');label.htmlFor='workspace-guidance';
    label.append(el('h3','','AGENTS.md'),el('p','muted','Instructions for research in this workspace.'));
    const input=el('textarea');input.id='workspace-guidance';input.value=state.draftGuidance;input.maxLength=20000;input.disabled=state.formSaving;
    input.oninput=()=>{state.draftGuidance=input.value;const save=document.querySelector<HTMLButtonElement>('[data-save]');if(save)save.disabled=!state.dirty()||state.formSaving;};
    box.append(label,input);wrap.append(box,saveActions(state,'guidance'));
  }
  return wrap;
}
function settingsRow(title:string,description:string,control:HTMLElement):HTMLElement {
  const row=el('div','settings-row'),label=el('div','settings-label');
  label.append(el('h3','',title),el('p','muted',description));row.append(label,control);return row;
}
export function identity(state:Explorer,render:()=>void):HTMLElement {
  const wrap=el('div','identity-view');if(!state.form)return wrap;
  const form=el('div','settings-form'),name=el('div','inline-control');
  const nameValue=el('span','fade',state.draftName);nameValue.title=state.draftName;
  const editName=iconButton('Edit workspace name',()=>nameDialog(state,render),'edit');editName.disabled=state.formSaving;
  name.append(nameValue,editName);
  const mode=state.form.mode;
  form.append(settingsRow('Workspace Name','The name shown throughout Beale.',name),settingsRow('Mode','The research domain selected when this workspace was created.',el('div','read-only-value',`${mode.charAt(0).toUpperCase()}${mode.slice(1)} Mode`)));
  const logo=el('div','inline-control logo-control'),canvas=el('canvas');canvas.width=64;canvas.height=64;canvas.className='workspace-logo';
  if(state.draftLogo.length===16384){canvas.getContext('2d')?.putImageData(new ImageData(new Uint8ClampedArray(state.draftLogo),64,64),0,0);logo.append(canvas);}else logo.append(icon('folder'));
  const upload=el('input','sr-only');upload.type='file';upload.accept='image/png,image/jpeg,image/webp';upload.setAttribute('aria-label','Workspace logo file');upload.disabled=state.formSaving;
  upload.onchange=()=>{const file=upload.files?.[0];if(file)void loadLogo(state,file,render);};
  const replace=button(state.draftLogo.length?'Replace Logo':'Upload Logo',()=>upload.click(),'form-button');replace.disabled=state.formSaving;
  const remove=button('Remove',()=>{state.draftLogo=[];render();},'form-button');remove.disabled=state.formSaving||!state.draftLogo.length;logo.append(replace,remove,upload);
  form.append(settingsRow('Workspace Logo','Optional PNG, JPEG, or WebP image. Save Changes to apply.',logo),settingsRow('Workspace Directory','Directory for this workspace on the host.',el('div','directory-value',state.form.directory)),settingsRow('Research Kit','Optional surface and rule acquisition kit.',el('div','read-only-value','None')));
  wrap.append(form,saveActions(state,'identity'));return wrap;
}
async function loadLogo(state:Explorer,file:File,render:()=>void):Promise<void> {
  const workspace=state.selected?.id;
  try {
    if(!['image/png','image/jpeg','image/webp'].includes(file.type)||file.size>8_000_000)throw new Error('Choose a PNG, JPEG, or WebP image up to 8 MB.');
    const bitmap=await createImageBitmap(file),canvas=document.createElement('canvas');canvas.width=64;canvas.height=64;
    const context=canvas.getContext('2d');if(!context){bitmap.close();throw new Error('Could not load image.');}
    const scale=Math.min(64/bitmap.width,64/bitmap.height),w=bitmap.width*scale,h=bitmap.height*scale;
    context.drawImage(bitmap,(64-w)/2,(64-h)/2,w,h);bitmap.close();
    if(workspace===state.selected?.id){state.draftLogo=Array.from(context.getImageData(0,0,64,64).data);state.error='';render();}
  } catch(error) {if(workspace===state.selected?.id){state.error=error instanceof Error?error.message:'Could not load image.';render();}}
}
function nameDialog(state:Explorer,render:()=>void):void {
  const input=el('input');input.value=state.draftName;input.maxLength=200;input.setAttribute('aria-label','Workspace name');let dialog:HTMLDialogElement;
  const apply=button('Apply',()=>{const name=input.value.trim();if(!name)return;state.draftName=name;dialog.close();render();},'form-button');
  dialog=modal('Edit workspace name',input,[button('Cancel',()=>dialog.close(),'form-button'),apply]);input.focus();input.select();
}
function removeWorkspaceDialog(state:Explorer):void {
  if(!state.form)return;const savedName=state.form.name,body=el('div','remove-workspace');
  body.append(el('p','modal-copy','Unregister this workspace? Its directory, research history, and settings will be preserved.'),el('p','modal-copy',`Type ${savedName} to confirm.`));
  const input=el('input');input.setAttribute('aria-label','Confirm workspace name');body.append(input);let dialog:HTMLDialogElement;
  const remove=button('Remove Workspace',()=>{dialog.close();void state.removeWorkspace(input.value);},'form-button danger');remove.disabled=true;
  input.oninput=()=>{remove.disabled=input.value!==savedName;};dialog=modal('Remove Workspace',body,[button('Cancel',()=>dialog.close(),'form-button'),remove]);input.focus();
}
