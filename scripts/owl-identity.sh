#!/usr/bin/env bash
# Canonical Owltype identity manifest sourced by manifest, install, smoke, and release scripts.

OWL_PRODUCT_NAME="Owltype Input Method"
OWL_PRODUCT_NAME_ZH="法墨输入法"
OWL_PREVIOUS_PRODUCT_NAME_ZH="猫头鹰"
OWL_BUNDLE_ID="im.owltype.inputmethod.Owltype"
OWL_SOURCE_ID_HANS="im.owltype.inputmethod.Owltype.Hans"
OWL_SOURCE_ID_HANT="im.owltype.inputmethod.Owltype.Hant"
OWL_CONNECTION="Owltype_Connection"
OWL_INSTALL_PATH="/Library/Input Methods/Owltype.app"
OWL_DATA_ROOT="$HOME/Library/Application Support/Owltype"
OWL_ICON_FILE="Owltype"
OWL_MENU_ICON="OwlMenuIcon.pdf"

SQUIRREL_BUNDLE_ID="$(printf '%s.%s.%s.%s' im rime inputmethod Squirrel)"
SQUIRREL_APP="/Library/Input Methods/Squirrel.app"
