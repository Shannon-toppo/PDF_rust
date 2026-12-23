#!/usr/bin/env python3
"""暗号化 PDF テストフィクスチャを PyMuPDF で生成する。

各リビジョンで「Hello, Encrypted PDF!」を含む 1 ページの PDF を、
ユーザーパスワード = "" / オーナーパスワード = "owner-secret" で保護して保存する。

MuPDF が書き出せない構成（R5 = Acrobat 9 の暫定方式と、/EncryptMetadata false）は
仕様の手順を `cryptography`（OpenSSL）で直接組み立て、書き出す前に MuPDF で
開けることを確認する。

実行: `python gen_encrypted_pdfs.py`（全部）
      `python gen_encrypted_pdfs.py manual`（直接組み立てる分だけ）
依存: `pip install pymupdf cryptography`
"""
import hashlib
import os
import struct
import sys

try:
    import fitz  # PyMuPDF
except ImportError:
    print("PyMuPDF not installed. `pip install pymupdf`", file=sys.stderr)
    sys.exit(1)

HERE = os.path.dirname(os.path.abspath(__file__))
TEXT = "Hello, Encrypted PDF!"
TITLE = "Encrypted Title"  # 文字列の復号確認用（直接組み立てる分のみ）
# 平文メタデータの確認用。AES の復号が「成功」してしまう 16 の倍数の長さにする。
XMP = b"<x:xmpmeta>Plain XMP Metadata</x:xmpmeta>".ljust(64)


def build_plain() -> bytes:
    doc = fitz.open()
    page = doc.new_page(width=612, height=792)  # US Letter
    page.insert_text((72, 720), TEXT, fontname="Helvetica", fontsize=16)
    return doc.tobytes()


def encrypt(plain: bytes, encryption: int, name: str):
    doc = fitz.open(stream=plain, filetype="pdf")
    # owner_pw を設定するとセキュリティが有効化される。user_pw は空のまま。
    out = doc.tobytes(
        encryption=encryption,
        owner_pw="owner-secret",
        user_pw="",
        # 全パーミッションを許可（読み取りは P 制限の影響を受けない）
        permissions=int(
            fitz.PDF_PERM_ACCESSIBILITY
            | fitz.PDF_PERM_PRINT
            | fitz.PDF_PERM_COPY
            | fitz.PDF_PERM_ANNOTATE
        ),
    )
    path = os.path.join(HERE, name)
    with open(path, "wb") as f:
        f.write(out)
    print(f"wrote {path} ({len(out)} bytes)")


def aes_cbc(key: bytes, iv: bytes, data: bytes) -> bytes:
    """AES-CBC（パディング無し）。鍵長 16 / 32 で AES-128 / AES-256 になる。"""
    from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes

    enc = Cipher(algorithms.AES(key), modes.CBC(iv)).encryptor()
    return enc.update(data) + enc.finalize()


def rc4(key: bytes, data: bytes) -> bytes:
    from cryptography.hazmat.decrepit.ciphers.algorithms import ARC4
    from cryptography.hazmat.primitives.ciphers import Cipher

    return Cipher(ARC4(key), mode=None).encryptor().update(data)


def md5(data: bytes) -> bytes:
    return hashlib.md5(data).digest()


def hexstr(data: bytes) -> bytes:
    return b"<" + data.hex().upper().encode() + b">"


def aes_string(key: bytes, data: bytes) -> bytes:
    """PDF の AES 暗号化データ（IV 16 バイト + PKCS#5 パディング付き CBC）。"""
    iv = os.urandom(16)
    pad = 16 - len(data) % 16
    return iv + aes_cbc(key, iv, data + bytes([pad]) * pad)


PERMS = -3340  # MuPDF が出力するフィクスチャと同じ /P


def setup_r4(user_pw: bytes, owner_pw: bytes, file_id: bytes, encrypt_metadata: bool):
    """V4 / R4 / AESV2 の (/Encrypt の中身, 暗号化関数) を返す（ISO 32000-1 §7.6.3）。"""
    pad = bytes.fromhex("28BF4E5E4E758A4164004E56FFFA01082E2E00B6D0683E802F0CA9FE6453697A")

    def md5_50(data: bytes) -> bytes:
        h = md5(data)
        for _ in range(50):
            h = md5(h)
        return h

    def rc4_20(key: bytes, data: bytes) -> bytes:
        for i in range(20):
            data = rc4(bytes(b ^ i for b in key), data)
        return data

    # Algorithm 3: /O
    o = rc4_20(md5_50((owner_pw + pad)[:32]), (user_pw + pad)[:32])
    # Algorithm 2: ファイル鍵（メタデータを暗号化しないときは FFFFFFFF を足す）
    seed = (user_pw + pad)[:32] + o + struct.pack("<i", PERMS) + file_id
    file_key = md5_50(seed + (b"" if encrypt_metadata else b"\xff" * 4))
    # Algorithm 5: /U
    u = rc4_20(file_key, md5(pad + file_id)).ljust(32, b"\0")

    def crypt(num: int, data: bytes) -> bytes:
        return aes_string(md5(file_key + struct.pack("<I", num)[:3] + b"\0\0sAlT"), data)

    entries = b"/V 4/R 4/Length 128/CF<</StdCF<</AuthEvent/DocOpen/CFM/AESV2/Length 16>>>>"
    return entries + b"/U%s/O%s" % (hexstr(u), hexstr(o)), crypt


def setup_v5(r: int, user_pw: bytes, owner_pw: bytes, encrypt_metadata: bool, pad_to: int):
    """V5 / AESV3 の (/Encrypt の中身, 暗号化関数) を返す。

    R5 は ExtensionLevel 3 の Algorithm 3.8-3.10、R6 は ISO 32000-2 の
    Algorithm 8-10。両者の違いはパスワードのハッシュだけ。
    """

    def pw_hash(pw: bytes, salt: bytes, u: bytes = b"") -> bytes:
        k = hashlib.sha256(pw + salt + u).digest()
        if r == 5:
            return k
        rounds = 0  # R6: Algorithm 2.B
        while True:
            e = aes_cbc(k[:16], k[16:32], (pw + k + u) * 64)
            algo = (hashlib.sha256, hashlib.sha384, hashlib.sha512)[sum(e[:16]) % 3]
            k = algo(e).digest()
            rounds += 1
            if rounds >= 64 and e[-1] <= rounds - 32:
                return k[:32]

    file_key = os.urandom(32)
    # /U と /UE
    uvs, uks = os.urandom(8), os.urandom(8)
    u = pw_hash(user_pw, uvs) + uvs + uks
    ue = aes_cbc(pw_hash(user_pw, uks), bytes(16), file_key)
    # /O と /OE（ハッシュに /U の 48 バイトを混ぜる）
    ovs, oks = os.urandom(8), os.urandom(8)
    o = pw_hash(owner_pw, ovs, u) + ovs + oks
    oe = aes_cbc(pw_hash(owner_pw, oks, u), bytes(16), file_key)
    # /Perms（1 ブロックの ECB = IV 0 の CBC）
    perms = struct.pack("<i", PERMS) + b"\xff" * 4
    perms += (b"T" if encrypt_metadata else b"F") + b"adb" + os.urandom(4)

    entries = b"/V 5/R %d/Length 256/CF<</StdCF<</AuthEvent/DocOpen/CFM/AESV3/Length 32>>>>" % r
    entries += b"/U%s/UE%s/O%s/OE%s/Perms%s" % (
        hexstr(u.ljust(pad_to, b"\0")),
        hexstr(ue),
        hexstr(o.ljust(pad_to, b"\0")),
        hexstr(oe),
        hexstr(aes_cbc(file_key, bytes(16), perms)),
    )
    return entries, lambda _num, data: aes_string(file_key, data)


def encrypt_manual(
    name: str,
    r: int,
    user_pw: bytes = b"",
    owner_pw: bytes = b"owner-secret",
    pad_to: int = 48,
    plain_metadata: bool = False,
):
    """MuPDF が書き出せない構成の PDF を、仕様の手順から直接組み立てて書き出す。

    `pad_to` は V5 の /U・/O の長さ。有効なのは先頭 48 バイトで、それより長い値を
    指定するとゼロで埋める（余分なパディングを持つファイルの再現用）。

    `plain_metadata` は /EncryptMetadata false にして、暗号化しないストリームを
    2 種類加える（8 番: 文書の /Metadata、9 番: /Crypt /Identity フィルタ付き）。
    """
    file_id = os.urandom(16)
    if r == 4:
        entries, crypt = setup_r4(user_pw, owner_pw, file_id, not plain_metadata)
    else:
        entries, crypt = setup_v5(r, user_pw, owner_pw, not plain_metadata, pad_to)

    content = crypt(5, f"BT /F1 16 Tf 72 720 Td ({TEXT}) Tj ET".encode())
    objects = [
        b"<</Type/Catalog/Pages 2 0 R%s>>" % (b"/Metadata 8 0 R" if plain_metadata else b""),
        b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]"
        b"/Resources<</Font<</F1 4 0 R>>>>/Contents 5 0 R>>",
        b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        b"<</Length %d>>\nstream\n%s\nendstream" % (len(content), content),
        b"<</Title %s>>" % hexstr(crypt(6, TITLE.encode())),
        b"<</Filter/Standard/P %d/EncryptMetadata %s/StmF/StdCF/StrF/StdCF%s>>"
        % (PERMS, b"false" if plain_metadata else b"true", entries),
    ]
    if plain_metadata:
        stream = b"/Length %d>>\nstream\n%s\nendstream" % (len(XMP), XMP)
        objects.append(b"<</Type/Metadata/Subtype/XML" + stream)
        # /Crypt の経路だけを確認できるよう、あえて /Type を付けない。
        objects.append(b"<</Filter/Crypt/DecodeParms<</Name/Identity>>" + stream)
    out = bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n")
    offsets = []
    for num, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += b"%d 0 obj\n%s\nendobj\n" % (num, body)
    xref = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1)
    for off in offsets:
        out += b"%010d 00000 n \n" % off
    out += b"trailer\n<</Size %d/Root 1 0 R/Info 6 0 R/Encrypt 7 0 R/ID[%s%s]>>\n" % (
        len(objects) + 1,
        hexstr(file_id),
        hexstr(file_id),
    )
    out += b"startxref\n%d\n%%%%EOF\n" % xref

    # 書き出す前に、独立した実装（MuPDF）で両方のパスワードが通ることを確認する。
    # authenticate の戻り値は 1=認証不要 / 2=ユーザー / 4=オーナー のビット和。
    for pw, bit in ((user_pw, 2), (owner_pw, 4)):
        doc = fitz.open(stream=bytes(out), filetype="pdf")
        assert doc.authenticate(pw.decode()) & bit, f"{name}: MuPDF rejected {pw!r}"
        assert f"R{r} " in doc.metadata["encryption"], f"{name}: unexpected revision"
        assert TEXT in doc[0].get_text(), f"{name}: MuPDF text mismatch"
        assert doc.metadata["title"] == TITLE, f"{name}: MuPDF title mismatch"
        if plain_metadata:
            assert doc.xref_stream(9) == XMP, f"{name}: MuPDF /Crypt stream mismatch"

    path = os.path.join(HERE, name)
    with open(path, "wb") as f:
        f.write(out)
    print(f"wrote {path} ({len(out)} bytes)")


def main_manual():
    encrypt_manual("encrypted_aes_256_r5.pdf", 5)
    encrypt_manual("encrypted_aes_256_r5_userpw.pdf", 5, user_pw=b"user-secret", pad_to=127)
    encrypt_manual("encrypted_aes_128_plainmeta.pdf", 4, plain_metadata=True)
    encrypt_manual("encrypted_aes_256_r5_plainmeta.pdf", 5, plain_metadata=True)
    encrypt_manual("encrypted_aes_256_plainmeta.pdf", 6, plain_metadata=True)


def main():
    if sys.argv[1:] == ["manual"]:
        main_manual()
        return

    plain = build_plain()
    # 確認用に平文も保存
    with open(os.path.join(HERE, "encrypted_plain.pdf"), "wb") as f:
        f.write(plain)

    # PyMuPDF の定数:
    #   PDF_ENCRYPT_RC4_40   = 2  (V=1, R=2)
    #   PDF_ENCRYPT_RC4_128  = 3  (V=2, R=3)
    #   PDF_ENCRYPT_AES_128  = 4  (V=4, R=4, AESV2)
    #   PDF_ENCRYPT_AES_256  = 6  (V=5, R=6, AESV3)
    encrypt(plain, fitz.PDF_ENCRYPT_RC4_40, "encrypted_rc4_40.pdf")
    encrypt(plain, fitz.PDF_ENCRYPT_RC4_128, "encrypted_rc4_128.pdf")
    encrypt(plain, fitz.PDF_ENCRYPT_AES_128, "encrypted_aes_128.pdf")
    encrypt(plain, fitz.PDF_ENCRYPT_AES_256, "encrypted_aes_256.pdf")
    main_manual()


if __name__ == "__main__":
    main()
