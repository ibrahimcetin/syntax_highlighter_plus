import json
from dataclasses import dataclass

@dataclass
class User:
    """A user record."""
    id: int
    name: str = "anonymous"

async def fetch(users: list[User], limit: int = 10) -> dict[str, int]:
    # Collect totals
    total = 0
    for i, user in enumerate(users[:limit]):
        total += user.id * 1.25
        print(f"{i:>3}: {user.name!r} {total}")
    return {"total": total, "ok": True, "none": None}

if __name__ == "__main__":
    print(json.dumps({"a": [1, 2, 3]}, indent=2))
