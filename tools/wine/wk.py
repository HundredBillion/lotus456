"""Record-level tools for .wk3/.wk4 probe files."""
import struct, sys
def records(b):
    pos=0; out=[]
    while pos+4<=len(b):
        op,ln=struct.unpack_from('<HH',b,pos); out.append((op,b[pos+4:pos+4+ln])); pos+=4+ln
        if op==1: break
    return out, b[pos:]
def build(recs, tail=b''):
    return b''.join(struct.pack('<HH',op,len(p))+p for op,p in recs)+tail
def macro_records(result, sheet=0, col=255, row=0):
    text=('{FILE-SAVE "%s";"1-2-3";;"replace"}{FILE-EXIT "yes"}'%result).encode()
    lab=(0x16, struct.pack('<HBB',row,sheet,col)+b"'"+text+b'\0')
    name=b'\\0'.ljust(16,b'\0')
    nm=(0x09, b'\0\0'+name+struct.pack('<HBB',row,sheet,col)*2)
    return [nm, lab]
def insert(recs, extra, before_op):
    i=next(i for i,(op,_) in enumerate(recs) if op==before_op)
    return recs[:i]+extra+recs[i:]

def trailer_fixups(b, start):
    """Trailer-relative positions of u32 file offsets that point into the trailer."""
    t=b[start:]
    return [i for i in range(len(t)-3) if start<=struct.unpack_from('<I',t,i)[0]<len(b)]

def build123(recs, template):
    """Build a .123 from records, moving the template's trailer and its offsets."""
    old_recs, tail = records(template)
    old_start = len(template)-len(tail)
    body = build(recs)
    delta = len(body)-old_start
    t = bytearray(tail)
    for i in trailer_fixups(template, old_start):
        v = struct.unpack_from('<I', t, i)[0]
        struct.pack_into('<I', t, i, v+delta)
    return body+bytes(t)
