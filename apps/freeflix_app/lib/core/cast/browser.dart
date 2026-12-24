import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';

import 'relay.dart';
import 'screen.dart';

/// Any television with a browser, and any computer: it opens a short address,
/// and the page plays what this device chooses.
class BrowserScreen implements CastScreen {
  BrowserScreen(this.relay, {this.invitation = ''});

  final CastRelay relay;

  /// Shown on the page until the viewer presses OK.
  final String invitation;

  @override
  final ValueNotifier<CastStatus> status = ValueNotifier(const CastStatus());

  /// What to type in the browser, null without a home network.
  String? address;

  InternetAddress? _self;
  Timer? _timer;
  DateTime? _heard;
  int _film = 0;
  Map<String, dynamic> _video = const {};

  /// Orders are numbered: the page obeys each of them once.
  int _order = 0;
  Map<String, dynamic> _wish = const {};

  @override
  Future<void> connect() async {
    final self = _self = await CastRelay.self();
    if (self == null) throw const CastRefusal(CastReason.unreachable);
    address = '${self.address}:${relay.port}';
    relay
      ..page = _page(invitation)
      ..onPage = _answer;
    _timer = Timer.periodic(const Duration(seconds: 2), (_) {
      final heard = _heard;
      if (heard != null &&
          status.value.phase != CastPhase.ended &&
          DateTime.now().difference(heard) > const Duration(seconds: 25)) {
        status.value = status.value.copyWith(phase: CastPhase.lost);
        _heard = null;
      }
    });
  }

  @override
  Future<void> load(CastVideo video) async {
    status.value = status.value.copyWith(
      phase: _heard == null ? CastPhase.connecting : CastPhase.loading,
      position: video.start,
    );
    relay.serve(video.source, video.headers);
    final facts = await relay.inspect();
    if (facts.kind == StreamKind.dash || facts.kind == StreamKind.transport) {
      throw const CastRefusal(CastReason.format);
    }
    _wish = const {};
    _video = {
      'film': ++_film,
      'src': relay.address(_self!, facts),
      'type': mimeOf(facts.kind),
      'title': video.title,
      'start': facts.live ? 0 : video.start.inMilliseconds / 1000,
    };
    status.value = CastStatus(
      phase: _heard == null ? CastPhase.connecting : CastPhase.loading,
      position: video.start,
      duration: facts.duration,
      volume: 1,
      at: DateTime.now(),
    );
  }

  Map<String, dynamic> _answer(Map<String, String> said) {
    _heard = DateTime.now();
    if (said['film'] == '$_film') {
      final time = double.tryParse(said['time'] ?? '');
      final length = double.tryParse(said['length'] ?? '');
      status.value = status.value.copyWith(
        phase: switch (said['state']) {
          'playing' => CastPhase.playing,
          'paused' => CastPhase.paused,
          'ended' => CastPhase.ended,
          'failed' => CastPhase.failed,
          _ => CastPhase.loading,
        },
        position: time == null || !time.isFinite
            ? null
            : Duration(milliseconds: (time * 1000).round()),
        duration: length != null && length.isFinite && length > 0
            ? Duration(milliseconds: (length * 1000).round())
            : null,
      );
    } else if (status.value.phase == CastPhase.connecting) {
      status.value = status.value.copyWith(phase: CastPhase.loading);
    }
    return {..._video, 'order': _order, ..._wish};
  }

  void _want(Map<String, dynamic> wish) {
    _order++;
    _wish = wish;
  }

  @override
  Future<void> play() async => _want({'do': 'play'});

  @override
  Future<void> pause() async => _want({'do': 'pause'});

  @override
  Future<void> seek(Duration position) async {
    status.value = status.value.copyWith(position: position);
    _want({'do': 'seek', 'to': position.inMilliseconds / 1000});
  }

  @override
  Future<void> setVolume(double level) async {
    status.value = status.value.copyWith(volume: level);
    _want({'do': 'volume', 'to': level});
  }

  @override
  Future<void> close() async {
    _timer?.cancel();
    _video = const {'film': -1};
    if (_heard != null) {
      // Time for the page to hear that it is over.
      await Future<void>.delayed(const Duration(milliseconds: 1300));
    }
    relay
      ..page = null
      ..onPage = null;
  }

  /// Written for the oldest browsers: nothing here is younger than 2012.
  static String _page(String invitation) =>
      '''<!DOCTYPE html><html><head><meta charset="utf-8"><title>FreeFlix CLI App</title>
<meta name="viewport" content="width=device-width">
<style>html,body{margin:0;height:100%;background:#0b0b10;color:#fff;font-family:sans-serif;overflow:hidden}
video{position:absolute;left:0;top:0;width:100%;height:100%;background:#000}
#v{position:absolute;left:0;top:0;width:100%;height:100%;background:#0b0b10;text-align:center}
#b{margin-top:22%;padding:24px 60px;font-size:34px;border:0;border-radius:14px;background:#e6b45c;color:#111}
#t{font-size:26px;margin-top:30px;color:#bbb}</style></head><body>
<video id="p" playsinline></video>
<div id="v"><button id="b" autofocus></button><div id="t"></div></div>
<script>
var p=document.getElementById('p'),v=document.getElementById('v'),b=document.getElementById('b'),t=document.getElementById('t');
var film=0,order=0,start=0,state='',ready=false;
b.appendChild(document.createTextNode(${jsonEncode(invitation).replaceAll('<', r'\u003c')}));
function go(){ready=true;v.style.display='none';try{var r=p.play();if(r&&r['catch'])r['catch'](function(){v.style.display='block'})}catch(e){}}
b.onclick=go;document.onkeydown=function(e){if(v.style.display!='none'&&(e.keyCode==13||e.keyCode==32))go()};
p.onplaying=function(){state='playing';v.style.display='none'};p.onpause=function(){if(!p.ended)state='paused'};
p.onwaiting=function(){state='loading'};p.onended=function(){state='ended'};p.onerror=function(){if(film>0)state='failed'};
p.onloadedmetadata=function(){if(start>0){try{p.currentTime=start}catch(e){}start=0}};
function hear(a){
if(a.film==-1){p.pause();p.removeAttribute('src');film=-1;v.style.display='block';t.innerHTML='';return}
if(a.film&&a.film!=film){film=a.film;order=a.order;start=a.start;state='loading';t.innerHTML='';t.appendChild(document.createTextNode(a.title));p.src=a.src;p.load();if(ready||film>1)go();return}
if(a.order!=order){order=a.order;
if(a['do']=='play')go();if(a['do']=='pause')p.pause();if(a['do']=='seek')p.currentTime=a.to;if(a['do']=='volume')p.volume=a.to}}
function ask(){var x=new XMLHttpRequest(),u='/state?film='+film+'&state='+state+'&time='+(start>0?start:p.currentTime||0)+'&length='+(p.duration||0)+'&n='+new Date().getTime();
x.open('GET',u,true);x.onreadystatechange=function(){if(x.readyState==4){if(x.status==200){try{hear(JSON.parse(x.responseText))}catch(e){}}setTimeout(ask,900)}};x.send()}
ask();
</script></body></html>''';
}
