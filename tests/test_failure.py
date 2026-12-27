"""An error in a word or two, for a line with no room for the rest."""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from handler.agent.main import failure


class Refusal(Exception):
    def __init__(self, code, text="no"):
        super().__init__(text)
        self.status_code = code


def test_each_kind():
    for error, short in [
        (RuntimeError("There is no API key for https://host/v1. Set HOST_KEY"), "No API key"),
        (Refusal(401), "API key refused"), (Refusal(404), "Model not found"), (Refusal(429), "Rate limited"),
        (Refusal(413), "Chat too long"), (Refusal(400, "context_length_exceeded"), "Chat too long"),
        (Refusal(400), "Request refused"), (Refusal(500), "Provider error"),
        (TimeoutError("read"), "Timed out"), (ConnectionError("connection reset"), "No connection"),
        ("The read operation timed out", "Timed out"), (KeyError("x"), "Reply failed"), (ValueError(), "Reply failed"),
    ]:
        assert failure(error)[0] == short, (error, failure(error))
    assert failure(ValueError())[1] == "ValueError" and failure("lost it")[1] == "Lost it"


if __name__ == "__main__":
    test_each_kind()
    print("ok test_each_kind")
