(() => {
  const $ = (s, root = document) => root.querySelector(s);
  const $$ = (s, root = document) => [...root.querySelectorAll(s)];
  const esc = (v = '') => String(v).replace(/[&<>"']/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
  const state = { projects: [], assets: [], activeProject: '', activeView: 'overview' };
  const views = ['overview','projects','assets','editor','review'];

  async function api(path, options = {}) {
    const response = await fetch(path, { headers: { 'Content-Type':'application/json', ...(options.headers || {}) }, ...options });
    const data = response.status === 204 ? null : await response.json().catch(() => null);
    if (!response.ok) throw new Error(data?.error || `Request failed (${response.status})`);
    return data;
  }
  function toast(message, kind = 'success') {
    const node = document.createElement('div'); node.className = `toast ${kind}`; node.textContent = message;
    $('#toast-region').append(node); setTimeout(() => node.remove(), 3600);
  }
  function setView(name) {
    if (!views.includes(name)) return;
    state.activeView = name;
    $$('.view').forEach(v => v.classList.toggle('active-view', v.id === `view-${name}`));
    $$('.nav-item').forEach(a => a.classList.toggle('active', a.dataset.view === name));
    const label = ({overview:'Overview',projects:'Projects',assets:'Asset library',editor:'Short builder',review:'Review & export'})[name];
    $('#crumb-current').textContent = label;
    if (name === 'assets') renderAssets();
    if (name === 'editor') prepareEditor();
    if (name === 'review') prepareReview();
    window.location.hash = name;
  }
  function modal(open) { $('#project-modal').hidden = !open; if (open) setTimeout(() => $('#project-title').focus(), 30); }
  function projectCard(p) {
    const progress = p.status === 'rendering' ? 'RENDERING' : p.approval_status === 'approved' ? 'APPROVED' : p.render_path ? 'REVIEW' : p.timeline ? 'EDITING' : 'DRAFT';
    const date = new Date(Number(p.updated_at) * 1000).toLocaleDateString(undefined, { month:'short', day:'numeric' });
    return `<article class="project-card glass" data-project-card="${esc(p.id)}" tabindex="0" role="button" aria-label="Open project ${esc(p.title)}"><div class="project-art"><span class="project-status">${progress}</span><span class="art-label">POV STORY · ${p.target_duration}s</span></div><h3 class="project-title">${esc(p.title)}</h3><p class="project-subtitle">${esc(p.channel_profile.replaceAll('_',' '))} · ${p.target_duration}s vertical</p><div class="project-card-bottom"><span>UPDATED ${date.toUpperCase()}</span><span class="project-open">Open project ↗</span></div></article>`;
  }
  function renderProjects() {
    $('#stat-projects').textContent = state.projects.length;
    $('#project-count').textContent = state.projects.length;
    $('#heading-project-count').textContent = state.projects.length;
    $('#project-grid').innerHTML = state.projects.length ? state.projects.slice(0,3).map(projectCard).join('') : $('#project-grid').dataset.empty || $('#project-grid').innerHTML;
    if (!state.projects.length && !$('#project-grid .empty-card')) {
      $('#project-grid').innerHTML = `<div class="empty-card glass"><div class="empty-orbit"><span>✳</span></div><h3>Your next story starts here.</h3><p>Create a project to bring your footage, hook and captions into one focused workspace.</p><button class="create-button" id="empty-create">＋ Create a project</button></div>`;
    }
    $('#all-projects').innerHTML = state.projects.length ? state.projects.map(projectCard).join('') : `<div class="empty-card glass"><div class="empty-orbit"><span>✳</span></div><h3>No projects yet.</h3><p>Start a new project to begin building your first Short.</p><button class="create-button" data-create>＋ New project</button></div>`;
    for (const select of ['#asset-project','#editor-project','#review-project']) {
      const el = $(select), previous = el.value || state.activeProject;
      const options = select === '#review-project' ? state.projects.filter(p => p.render_path).map(p => `<option value="${esc(p.id)}">${esc(p.title)}</option>`).join('') : state.projects.map(p => `<option value="${esc(p.id)}">${esc(p.title)}</option>`).join('');
      el.innerHTML = `<option value="">Choose a project</option>${options}`;
      if ([...el.options].some(o => o.value === previous)) el.value = previous;
    }
    $$('.project-card').forEach(card => {
      const open = () => { state.activeProject = card.dataset.projectCard; const p = state.projects.find(x => x.id === state.activeProject); $('#editor-project').value = p?.id || ''; $('#asset-project').value = p?.id || ''; setView('editor'); };
      card.addEventListener('click', open); card.addEventListener('keydown', e => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); open(); } });
    });
  }
  async function refresh() {
    state.projects = await api('/api/projects');
    renderProjects();
    const [groups,summary]=await Promise.all([
      Promise.all(state.projects.map(project=>api(`/api/projects/${project.id}/assets`).catch(()=>[]))),
      api('/api/workspace')
    ]);
    const allAssets=groups.flat();
    $('#stat-assets').innerHTML=`${allAssets.length}<span class="stat-total"> assets</span>`;
    const unresolved=allAssets.filter(asset=>asset.review_status!=='approved').length;
    $('#rights-summary').textContent=unresolved?`${unresolved} need review`:allAssets.length?'Rights reviewed':'No assets yet';
    $('#stat-storage').textContent=formatBytes(summary.disk_usage_bytes);
    renderRecentJobs(summary.recent_jobs);
  }
  function formatBytes(bytes){if(!bytes)return '0 B';const units=['B','KB','MB','GB','TB'];const power=Math.min(Math.floor(Math.log(bytes)/Math.log(1024)),units.length-1);return `${(bytes/1024**power).toFixed(power?1:0)} ${units[power]}`;}
  function renderRecentJobs(jobs){
    if(!jobs.length){$('#latest-jobs').innerHTML='<div class="timeline-empty">Render jobs will appear here when you create a Short.</div>';return;}
    $('#latest-jobs').innerHTML=jobs.map(job=>{const stateClass=job.status==='completed'?'done':job.status==='failed'?'failed':['queued','validating','rendering'].includes(job.status)?'running':'';const time=new Date(Number(job.started_at)*1000).toLocaleString(undefined,{month:'short',day:'numeric',hour:'2-digit',minute:'2-digit'});return `<div class="job-row"><span class="job-title">${esc(job.title)}</span><span class="job-state ${stateClass}"><i></i>${esc(job.status)}${job.approval_status==='approved'?' · approved':''}</span><span class="job-time">${time}</span><span class="job-profile">1080 × 1920</span>${job.error?`<span class="job-error">${esc(job.error)}</span>`:''}</div>`;}).join('');
  }
  function selectedProject() { return $('#asset-project').value || $('#editor-project').value || $('#review-project').value || state.activeProject; }
  async function createProject(ev) {
    ev.preventDefault();
    try {
      const p = await api('/api/projects', { method:'POST', body:JSON.stringify({ title:$('#project-title').value.trim(), channel_profile:'pov_story', target_duration:Number($('#project-duration').value) }) });
      state.activeProject = p.id; modal(false); $('#project-form').reset(); await refresh(); setView('editor'); $('#editor-project').value = p.id; prepareEditor(); toast('Project created. Add your opening hook when you’re ready.');
    } catch (e) { toast(e.message,'error'); }
  }
  async function renderAssets() {
    const project = $('#asset-project').value || state.activeProject;
    if (!project) { $('#asset-list').innerHTML = `<div class="empty-card glass compact"><h3>Choose a project to view its assets.</h3><p>Only files placed in your YouCash inbox are scanned.</p></div>`; return; }
    $('#asset-project').value = project;
    try { state.assets = await api(`/api/projects/${project}/assets`); } catch(e) { toast(e.message,'error'); return; }
    $('#stat-assets').textContent = state.assets.length;
    const pending = state.assets.filter(a => a.review_status !== 'approved').length;
    $('#rights-summary').textContent = pending ? `${pending} need review` : state.assets.length ? 'Rights reviewed' : 'No assets yet';
    if (!state.assets.length) { $('#asset-list').innerHTML = `<div class="empty-card glass compact"><h3>No media found in your inbox.</h3><p>Place original or licensed media in <code>workspace/inbox/</code>, then scan again.</p></div>`; return; }
    $('#asset-list').innerHTML = state.assets.map(a => `<article class="asset-card panel glass" data-asset="${esc(a.id)}"><div class="asset-top"><div class="asset-info"><strong>${esc(a.file_name)}</strong><p>${a.duration.toFixed(1)} sec · ${a.width && a.height ? `${a.width} × ${a.height}` : 'audio'} · ${a.has_audio ? 'audio included' : 'no audio track'}</p></div><span class="rights-badge ${a.review_status==='approved'?'approved':''}">${esc(a.review_status.replaceAll('_',' '))}</span></div><div class="asset-media">${a.width&&a.height?`<video controls playsinline preload="metadata" src="/api/assets/${encodeURIComponent(a.id)}/preview" aria-label="Preview ${esc(a.file_name)}"></video>`:`<audio controls preload="none" src="/api/assets/${encodeURIComponent(a.id)}/preview" aria-label="Preview ${esc(a.file_name)}"></audio>`}</div><form class="rights-form" data-rights="${esc(a.id)}"><label>Source / licence<input name="source" value="${esc(a.source)}" placeholder="Creator-owned, licence URL…" required></label><label>Rights basis<select name="rights_basis">${['unresolved','original','licensed','written_permission','public_domain','review_commentary'].map(v=>`<option value="${v}" ${a.rights_basis===v?'selected':''}>${v.replaceAll('_',' ')}</option>`).join('')}</select></label><label>Review status<select name="review_status">${['unresolved','review_required','approved','rejected'].map(v=>`<option value="${v}" ${a.review_status===v?'selected':''}>${v.replaceAll('_',' ')}</option>`).join('')}</select></label><label>Allowed platforms<input name="allowed_platforms" value="${esc(a.allowed_platforms.join(', '))}" placeholder="youtube"></label><label class="wide">Permission evidence<input name="permission_evidence" value="${esc(a.permission_evidence)}" placeholder="Local evidence path or licence reference"></label><label class="wide">Permission expiry<input name="expiry_date" value="${esc(a.expiry_date||'')}" placeholder="YYYY-MM-DD (optional)"></label><label class="check-field"><input type="checkbox" name="commercial_use_allowed" ${a.commercial_use_allowed?'checked':''}> Commercial use allowed</label><label class="check-field"><input type="checkbox" name="attribution_required" ${a.attribution_required?'checked':''}> Attribution required</label><button type="submit" class="secondary-button small">Save rights</button></form></article>`).join('');
    $$('.rights-form').forEach(form => form.addEventListener('submit', saveRights));
  }
  async function scanAssets() {
    const id = $('#asset-project').value || state.activeProject;
    if (!id) { toast('Choose or create a project first.','error'); return; }
    try { state.assets = await api(`/api/projects/${id}/assets/scan`,{method:'POST',body:'{}'}); $('#asset-project').value=id; await renderAssets(); await refresh(); toast(`Inbox scan complete · ${state.assets.length} assets found.`); }
    catch(e) { toast(e.message,'error'); }
  }
  async function saveRights(ev) {
    ev.preventDefault(); const f=ev.currentTarget, d=new FormData(f);
    try { await api(`/api/assets/${f.dataset.rights}/rights`,{method:'PUT',body:JSON.stringify({source:d.get('source'),rights_basis:d.get('rights_basis'),allowed_platforms:String(d.get('allowed_platforms')).split(',').map(x=>x.trim()).filter(Boolean),commercial_use_allowed:d.has('commercial_use_allowed'),attribution_required:d.has('attribution_required'),permission_evidence:d.get('permission_evidence'),expiry_date:d.get('expiry_date')||null,review_status:d.get('review_status')})}); await renderAssets(); await refresh(); toast('Rights record saved.'); }
    catch(e){toast(e.message,'error');}
  }
  async function prepareEditor() {
    const pId=$('#editor-project').value||state.activeProject;
    if(pId && $('#editor-project').value!==pId) $('#editor-project').value=pId;
    const p=state.projects.find(x=>x.id===pId); if(!p) return;
    try { state.assets=await api(`/api/projects/${pId}/assets`); } catch { state.assets=[]; }
    $('#duration-select').value=String(p.target_duration); $('#hook-text').value=p.timeline?.hook||''; renderSegments(p.timeline?.segments||[]); renderCaptions(p.timeline?.captions||[]); $('#hook-counter').textContent=`${$('#hook-text').value.length} / 100`;
    const music=$('#music-asset'); music.innerHTML=`<option value="">No music track</option>${state.assets.filter(a=>a.width===0&&a.has_audio).map(a=>`<option value="${esc(a.id)}" ${p.timeline?.music_asset_id===a.id?'selected':''}>${esc(a.file_name)}${a.review_status==='approved'?'':' · rights pending'}</option>`).join('')}`;
  }
  function renderSegments(existing=[]) {
    const box=$('#segment-list'); if(!state.assets.length){box.innerHTML='<div class="timeline-empty">Scan your inbox in Asset library to load project clips.</div>';return;}
    const usable=state.assets;
    const values=existing.length?existing:[{asset_id:'',source_in:0,source_out:Math.min(20,usable[0]?.duration||20)}];
    box.innerHTML=values.map((v,i)=>`<div class="segment-row"><div class="segment-index"><b>${String(i+1).padStart(2,'0')}</b><select class="segment-asset" aria-label="Clip ${i+1}"><option value="">Choose asset</option>${usable.map(a=>`<option value="${esc(a.id)}" ${a.id===v.asset_id?'selected':''} ${a.width===0||a.review_status!=='approved'?'disabled':''}>${esc(a.file_name)}${a.review_status==='approved'?'':' · rights pending'}</option>`).join('')}</select></div><input class="segment-in" type="number" min="0" step="0.1" value="${Number(v.source_in)||0}" aria-label="Source in seconds"><input class="segment-out" type="number" min="0.1" step="0.1" value="${Number(v.source_out)||20}" aria-label="Source out seconds"><button type="button" class="remove-button" aria-label="Remove clip">×</button></div>`).join('');
    $$('.remove-button',box).forEach(btn=>btn.addEventListener('click',()=>{btn.closest('.segment-row').remove();renumberSegments();}));
  }
  function renumberSegments(){ $$('.segment-index b',$('#segment-list')).forEach((b,i)=>b.textContent=String(i+1).padStart(2,'0')); }
  function renderCaptions(rows=[]) { $('#caption-list').innerHTML=rows.map(captionRow).join(''); bindCaptionRemoval(); }
  function captionRow(c={text:'',start:3,end:6}) { return `<div class="caption-row"><input class="caption-text" maxlength="180" value="${esc(c.text)}" placeholder="Caption line" aria-label="Caption text"><input class="caption-start" type="number" min="0" step="0.1" value="${Number(c.start)||0}" aria-label="Caption start time"><input class="caption-end" type="number" min="0.1" step="0.1" value="${Number(c.end)||3}" aria-label="Caption end time"><button type="button" class="remove-button" aria-label="Remove caption">×</button></div>`; }
  function bindCaptionRemoval(){ $$('.caption-row .remove-button').forEach(b=>b.addEventListener('click',()=>b.closest('.caption-row').remove())); }
  async function addSegment(){
    const id=$('#editor-project').value||state.activeProject;if(!id){toast('Create a project first.','error');return;}
    try{state.assets=await api(`/api/projects/${id}/assets`);const row=document.createElement('div');row.innerHTML=segmentMarkup(state.assets);$('#segment-list').append(row.firstElementChild);renumberSegments();$('.remove-button',$('#segment-list').lastElementChild)?.addEventListener('click',e=>{e.currentTarget.closest('.segment-row').remove();renumberSegments();});}
    catch(e){toast(e.message,'error');}
  }
  function segmentMarkup(assets){return `<div class="segment-row"><div class="segment-index"><b>00</b><select class="segment-asset"><option value="">Choose asset</option>${assets.map(a=>`<option value="${esc(a.id)}" ${a.width===0||a.review_status!=='approved'?'disabled':''}>${esc(a.file_name)}${a.review_status==='approved'?'':' · rights pending'}</option>`).join('')}</select></div><input class="segment-in" type="number" min="0" step="0.1" value="0" aria-label="Source in seconds"><input class="segment-out" type="number" min="0.1" step="0.1" value="10" aria-label="Source out seconds"><button type="button" class="remove-button" aria-label="Remove clip">×</button></div>`;}
  async function saveTimeline(){
    const id=$('#editor-project').value||state.activeProject;const p=state.projects.find(x=>x.id===id);if(!p){toast('Choose a project first.','error');return false;}
    const rows=$$('.segment-row',$('#segment-list'));let time=0;const segments=[];
    for(const row of rows){const asset=row.querySelector('.segment-asset').value;const start=Number(row.querySelector('.segment-in').value);const end=Number(row.querySelector('.segment-out').value);if(!asset||!Number.isFinite(start)||!Number.isFinite(end)||end<=start){toast('Choose an asset and enter a valid source range for every clip.','error');return false;}const duration=end-start;segments.push({asset_id:asset,source_in:start,source_out:end,timeline_start:time,timeline_end:time+duration});time+=duration;}
    const duration=Number($('#duration-select').value);if(Math.abs(time-duration)>.05){toast(`Clip lengths total ${time.toFixed(1)} seconds. Adjust them to exactly ${duration} seconds.`,'error');return false;}
    const captions=$$('.caption-row',$('#caption-list')).map(r=>({text:r.querySelector('.caption-text').value.trim(),start:Number(r.querySelector('.caption-start').value),end:Number(r.querySelector('.caption-end').value)}));
    try{const t={version:1,project_id:id,output:{width:1080,height:1920,fps:30,duration_seconds:duration},hook:$('#hook-text').value.trim(),segments,captions,music_asset_id:$('#music-asset').value||null};await api(`/api/projects/${id}/timeline`,{method:'PUT',body:JSON.stringify(t)});await refresh();toast('Editing plan saved. Rights are checked again before rendering.');return true;}
    catch(e){toast(e.message,'error');return false;}
  }
  function parseSrtTimestamp(value) {
    const m=value.trim().match(/^(\d{2}):(\d{2}):(\d{2})[,.](\d{3})$/);
    return m ? Number(m[1])*3600+Number(m[2])*60+Number(m[3])+Number(m[4])/1000 : NaN;
  }
  async function importSrt(event) {
    const file=event.target.files?.[0]; if(!file)return;
    try {
      const text=(await file.text()).replace(/^\uFEFF/,'').replace(/\r/g,'');
      const imported=text.split(/\n\s*\n/).map(block=>{
        const lines=block.split('\n').filter(Boolean); const index=lines.findIndex(line=>line.includes('-->'));
        if(index<0)return null; const [start,end]=lines[index].split('-->').map(parseSrtTimestamp); const caption=lines.slice(index+1).join(' ').trim();
        return caption&&Number.isFinite(start)&&Number.isFinite(end)&&end>start?{text:caption,start,end}:null;
      }).filter(Boolean);
      if(!imported.length)throw new Error('No valid SRT caption cues were found.');
      $('#caption-list').insertAdjacentHTML('beforeend',imported.map(captionRow).join(''));bindCaptionRemoval();toast(`Imported ${imported.length} caption cues from ${file.name}.`);
    } catch(error){toast(error.message,'error');}
    event.target.value='';
  }
  async function prepareReview(){
    const pId=$('#review-project').value;const p=state.projects.find(x=>x.id===pId);
    if(!p){$('#review-player').innerHTML='<div class="review-empty"><div class="review-play-icon">▷</div><h3>Your next preview will appear here.</h3><p>Render a project from the builder, then return here to review it.</p><button class="text-button" data-view="editor">Open short builder ↗</button></div>';$('#review-meta').textContent='Your export details and rights status will appear here.';return;}
    if(p.render_path){$('#review-player').innerHTML=`<video class="review-video" controls playsinline preload="metadata" src="/api/projects/${encodeURIComponent(p.id)}/preview"></video>`;$('#review-meta').innerHTML=`<strong>${esc(p.title)}</strong><br>${p.target_duration}s · 1080 × 1920 · H.264 / AAC<br>Status: ${esc(p.approval_status||'awaiting human review')}<br>Export: workspace/renders/<br><span>Watch the entire short and check captions, sound, safe zones and rights notes before deciding.</span>`;}else{$('#review-player').innerHTML='<div class="review-empty"><h3>This project has no completed render yet.</h3><p>Save an editing plan and start the render from the builder.</p></div>';$('#review-meta').textContent='A completed render is required before approval.';}
  }
  async function startRender(){
    const id=$('#editor-project').value||state.activeProject;if(!id){toast('Choose a project first.','error');return;}
    try{const queued=await api(`/api/projects/${id}/render`,{method:'POST',body:'{}'});toast('Rendering your Short locally…');let job=queued;const deadline=Date.now()+180000;while(['queued','validating','rendering'].includes(job.status)&&Date.now()<deadline){await new Promise(resolve=>setTimeout(resolve,650));job=await api(`/api/jobs/${queued.id}`);}if(job.status==='failed'){toast(job.error||'Render failed.','error');return;}if(job.status!=='completed'){toast('Render is taking longer than expected. Check Review & export for its status.','error');return;}await refresh();$('#review-project').value=id;setView('review');prepareReview();toast('Render complete. Watch the preview and record your decision.');}
    catch(e){toast(e.message,'error');}
  }
  async function decision(value){const id=$('#review-project').value;if(!id){toast('Choose a rendered project first.','error');return;}try{const r=await api(`/api/projects/${id}/approval`,{method:'POST',body:JSON.stringify({decision:value,note:$('#approval-note').value.trim()})});await refresh();prepareReview();toast(value==='approved'?'Export approved and saved locally.':'Export rejected. Revise the plan and render a new version.');}catch(e){toast(e.message,'error');}}

  document.addEventListener('click', e => {
    const view = e.target.closest('[data-view]'); if(view){e.preventDefault();setView(view.dataset.view);return;}
    if(e.target.closest('#new-project,#empty-create,[data-create]')){modal(true);return;}
  });
  $('#project-form').addEventListener('submit',createProject);
  $('#modal-close').addEventListener('click',()=>modal(false));$('#cancel-modal').addEventListener('click',()=>modal(false));$('#project-modal').addEventListener('click',e=>{if(e.target.id==='project-modal')modal(false);});
  document.addEventListener('keydown',e=>{if(e.key==='Escape')modal(false);if((e.metaKey||e.ctrlKey)&&e.key==='Enter'&&state.activeView==='editor')saveTimeline();});
  $('#scan-assets').addEventListener('click',scanAssets);$('#asset-project').addEventListener('change',renderAssets);
  $('#editor-project').addEventListener('change',async e=>{state.activeProject=e.target.value;try{state.assets=await api(`/api/projects/${state.activeProject}/assets`);}catch{state.assets=[];}prepareEditor();});
  $('#review-project').addEventListener('change',prepareReview);
  $('#srt-file').addEventListener('change',importSrt);$('#add-segment').addEventListener('click',addSegment);$('#add-caption').addEventListener('click',()=>{$('#caption-list').insertAdjacentHTML('beforeend',captionRow());bindCaptionRemoval();$('.caption-text',$('#caption-list').lastElementChild)?.focus();});
  $('#save-timeline').addEventListener('click',saveTimeline);$('#render-short').addEventListener('click',async()=>{if(await saveTimeline())await startRender();});$('#hook-text').addEventListener('input',e=>$('#hook-counter').textContent=`${e.target.value.length} / 100`);
  $('#duration-select').addEventListener('change',e=>{const id=$('#editor-project').value;const p=state.projects.find(x=>x.id===id);if(p&&Number(e.target.value)!==p.target_duration)toast('Target duration comes from project settings. Create a new project to change it.','error');e.target.value=String(p?.target_duration||30);});
  $('#reject-export').addEventListener('click',()=>decision('rejected'));$('#approve-export').addEventListener('click',()=>decision('approved'));
  $('#help-button').addEventListener('click',()=>toast('Put authorised local footage in workspace/inbox. Create a project, scan, record rights, build a timeline, render and review.'));
  $('#phone-tilt').addEventListener('pointermove',e=>{const r=e.currentTarget.getBoundingClientRect();const x=(e.clientX-r.left)/r.width-.5,y=(e.clientY-r.top)/r.height-.5;e.currentTarget.style.transform=`rotateY(${-13+x*16}deg) rotateX(${3-y*10}deg) rotateZ(${-3+x*2}deg)`;});$('#phone-tilt').addEventListener('pointerleave',e=>e.currentTarget.style.transform='rotateY(-13deg) rotateX(3deg) rotateZ(-3deg)');
  $$('.thumb').forEach(t=>t.addEventListener('click',()=>{$$('.thumb').forEach(b=>b.classList.toggle('active',b===t));const scene=t.dataset.scene;const screen=$('#phone-screen');screen.classList.remove('flip-transition');void screen.offsetWidth;screen.classList.add('flip-transition');screen.style.background=scene='dusk'?'radial-gradient(ellipse at 51% 34%,#edc89188,transparent 34%),radial-gradient(ellipse at 60% 85%,#b9566477,transparent 38%),linear-gradient(160deg,#31354b,#8e5963 52%,#211b2d)':scene==='ember'?'radial-gradient(ellipse at 51% 34%,#ffd57a99,transparent 34%),radial-gradient(ellipse at 60% 85%,#bd423d88,transparent 38%),linear-gradient(160deg,#442a3b,#9a493e 52%,#201621)':'';$('#scene-caption').innerHTML=scene==='dusk'?'POV: the sun<br>sets on the old way.':scene==='ember'?'POV: you chose<br>to start again.':'POV: you chose<br>the harder path.';}));
  const glow=document.createElement('div');glow.className='cursor-glow';document.body.append(glow);window.addEventListener('pointermove',e=>{glow.style.left=`${e.clientX}px`;glow.style.top=`${e.clientY}px`;const card=e.target.closest('.reveal,.project-card,.preview-panel,.workflow-panel');if(card){const r=card.getBoundingClientRect();card.style.setProperty('--mx',`${e.clientX-r.left}px`);card.style.setProperty('--my',`${e.clientY-r.top}px`);}});
  if(location.hash.slice(1)&&views.includes(location.hash.slice(1)))setView(location.hash.slice(1));
  refresh().catch(e=>toast(`Studio could not load: ${e.message}`,'error'));
})();
